#[cfg(not(all(target_os = "emscripten", feature = "workers")))]
use bytes::Bytes;
use once_cell::sync::OnceCell;
use reqwest::multipart::Part;
use serde::{de, Deserialize, Deserializer, Serialize};
use std::{borrow::Cow, fmt, io, mem, path::PathBuf, sync::Arc};
use takecell::TakeCell;
use tokio::io::AsyncRead;

#[cfg(not(all(
    target_arch = "wasm32",
    any(
        target_os = "unknown",
        target_os = "none",
        all(target_os = "emscripten", feature = "workers")
    )
)))]
use {
    bytes::BytesMut,
    futures::stream,
    rc_box::ArcBox,
    reqwest::Body,
    std::{convert::Infallible, iter, pin::Pin, task},
    tokio::{
        io::{AsyncReadExt, ReadBuf},
        sync::watch,
    },
    tokio_util::codec::{Decoder, FramedRead},
};

use crate::types::{self, InputSticker};

/// This object represents the contents of a file to be uploaded.
///
/// Equality compares the file source and optional filename. Multipart
/// attachment ids are deliberately ignored; reader-backed files compare by
/// shared reader identity.
///
/// [The official docs](https://core.telegram.org/bots/api#inputfile).
#[derive(Debug, Clone)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(with = "String"))] // It is just a String in the TBA
pub struct InputFile {
    id: OnceCell<Arc<str>>,
    file_name: Option<Cow<'static, str>>,
    inner: InnerFile,
}

#[derive(Clone)]
enum InnerFile {
    Read(Read),
    File(PathBuf),
    Bytes(bytes::Bytes),
    Url(Box<url::Url>),
    FileId(types::FileId),
}

use InnerFile::*;

/// Decodes the standalone JSON representation of a file reference. A
/// multipart attachment name does not contain its bytes or identify a local
/// path.
pub(crate) fn deserialize_file_reference<'de, D>(deserializer: D) -> Result<InputFile, D::Error>
where
    D: Deserializer<'de>,
{
    parse_file_reference(String::deserialize(deserializer)?)
}

pub(crate) fn deserialize_optional_file_reference<'de, D>(
    deserializer: D,
) -> Result<Option<InputFile>, D::Error>
where
    D: Deserializer<'de>,
{
    Option::<String>::deserialize(deserializer)?.map(parse_file_reference).transpose()
}

fn parse_file_reference<E: de::Error>(value: String) -> Result<InputFile, E> {
    match teloxide_url::parse_whatwg_url(&value) {
        Ok(url) if matches!(url.scheme(), "http" | "https") && url.has_host() => {
            Ok(InputFile::url(url))
        }
        Ok(url) if url.scheme() == "attach" => {
            Err(E::custom("attach:// references require separately supplied multipart bytes"))
        }
        Err(url::ParseError::RelativeUrlWithoutBase)
            if !value.is_empty()
                && !value.contains(['/', '\\', ':'])
                && !value.chars().any(|ch| ch.is_control() || ch.is_whitespace()) =>
        {
            Ok(InputFile::file_id(types::FileId(value)))
        }
        _ => Err(E::custom("expected a Telegram file ID or an HTTP(S) URL")),
    }
}

#[path = "input_file_policy.rs"]
mod policy;
pub(crate) use policy::InputFileSourceKind;

impl PartialEq for InputFile {
    fn eq(&self, other: &Self) -> bool {
        self.file_name == other.file_name
            && match (&self.inner, &other.inner) {
                (Read(left), Read(right)) => Arc::ptr_eq(&left.inner, &right.inner),
                (File(left), File(right)) => left == right,
                (Bytes(left), Bytes(right)) => left == right,
                (Url(left), Url(right)) => left == right,
                (FileId(left), FileId(right)) => left == right,
                _ => false,
            }
    }
}

impl Eq for InputFile {}

impl InputFile {
    /// Creates an `InputFile` from an url.
    ///
    /// Notes:
    /// - When sending by URL the target file must have the correct MIME type
    ///   (e.g., `audio/mpeg` for [`SendAudio`], etc.).
    /// - In [`SendDocument`], sending by URL will currently only work for
    ///   `GIF`, `PDF` and `ZIP` files.
    /// - To use [`SendVoice`], the file must have the type audio/ogg and be no
    ///   more than 1MB in size. 1-20MB voice notes will be sent as files.
    /// - Other configurations may work but we can't guarantee that they will.
    ///
    /// [`SendAudio`]: crate::payloads::SendAudio
    /// [`SendDocument`]: crate::payloads::SendDocument
    /// [`SendVoice`]: crate::payloads::SendVoice
    #[must_use]
    pub fn url(url: url::Url) -> Self {
        Self::new(Url(Box::new(url)))
    }

    /// Creates an `InputFile` from a file id.
    ///
    /// File id can be obtained from
    ///
    /// Notes:
    /// - It is not possible to change the file type when resending by file id.
    ///   I.e. a video can't be sent as a photo, a photo can't be sent as a
    ///   document, etc.
    /// - It is not possible to resend thumbnails.
    /// - Resending a photo by file id will send all of its [sizes].
    /// - file id is unique for each individual bot and can't be transferred
    ///   from one bot to another.
    /// - file id uniquely identifies a file, but a file can have different
    ///   valid file_ids even for the same bot.
    ///
    /// [sizes]: crate::types::PhotoSize
    pub fn file_id(file_id: types::FileId) -> Self {
        Self::new(FileId(file_id))
    }

    /// Creates an `InputFile` from a file path.
    ///
    /// The WebAssembly Fetch transport does not support path uploads. Sending
    /// one fails before issuing an HTTP request; use [`Self::memory`] instead.
    pub fn file(path: impl Into<PathBuf>) -> Self {
        Self::new(File(path.into()))
    }

    /// Creates an `InputFile` from a in-memory bytes.
    pub fn memory(data: impl Into<bytes::Bytes>) -> Self {
        Self::new(Bytes(data.into()))
    }

    /// Set the file name for this file.
    pub fn file_name(mut self, name: impl Into<Cow<'static, str>>) -> Self {
        self.file_name = Some(name.into());
        self
    }

    /// Creates an `InputFile` from a in-memory bytes.
    ///
    /// Note: in some cases (e.g. sending the same `InputFile` multiple times)
    /// this may read the whole `impl AsyncRead` into memory.
    ///
    /// The WebAssembly Fetch transport does not support reader uploads. Sending
    /// one fails without polling the reader; use [`Self::memory`] instead.
    pub fn read(it: impl AsyncRead + Send + Unpin + 'static) -> Self {
        Self::new(Read(Read::new(Arc::new(TakeCell::new(it)))))
    }

    /// Shorthand for `Self { file_name: None, inner, id: default() }`
    /// (private because `InnerFile` is private implementation detail)
    fn new(inner: InnerFile) -> Self {
        Self { file_name: None, inner, id: OnceCell::new() }
    }

    /// Returns id of this file.
    ///
    /// This is used to coordinate with `attach://`.
    ///
    /// The lazy id is copied by clones made after initialization; clones
    /// made earlier initialize independently. A filename override does not
    /// reset an existing id. Identity is not content equality: cloned paths
    /// are opened separately, and filenames can differ for the same id.
    /// This id is used by standalone serialization. Multipart payloads with
    /// typed planning rebind repeated names in a request-local snapshot.
    /// Unplanned payloads may still emit repeated names.
    pub(crate) fn id(&self) -> &str {
        let random = || Arc::from(&*uuid::Uuid::new_v4().as_simple().encode_lower(&mut [0; 32]));
        self.id.get_or_init(random)
    }

    /// Returns the source category without initializing a multipart attachment
    /// id.
    pub(crate) fn source_kind(&self) -> InputFileSourceKind {
        match &self.inner {
            Read(_) => InputFileSourceKind::Reader,
            File(_) => InputFileSourceKind::Path,
            Bytes(_) => InputFileSourceKind::Memory,
            Url(_) => InputFileSourceKind::Url,
            FileId(_) => InputFileSourceKind::FileId,
        }
    }

    /// Returns `true` if this file needs an attachment i.e. it's not a file_id
    /// or url that can be serialized without any additional multipart parts.
    pub(crate) fn needs_attach(&self) -> bool {
        self.source_kind().needs_attach()
    }

    #[cfg(test)]
    pub(crate) fn attachment_id_initialized(&self) -> bool {
        self.id.get().is_some()
    }

    /// Binds an upload in a private multipart snapshot, not the caller's file.
    pub(crate) fn bind_multipart_occurrence(&mut self, ordinal: usize) {
        debug_assert!(self.needs_attach());
        self.id = OnceCell::from(Arc::from(format!("file-{ordinal}")));
    }

    /// Takes this file out.
    ///
    /// **Note**: this replaces `self` with a dummy value, this function should
    /// only be used when the file is about to get dropped.
    pub(crate) fn take(&mut self) -> Self {
        mem::replace(self, InputFile::file_id(types::FileId(String::new())))
    }

    /// Returns an attach string for `multipart/form-data` in the form of
    /// `"attach://{id}"` if this file should be uploaded via
    /// `multipart/form-data`, or the value if it may be uploaded in any way (ie
    /// it's an URL or file id).
    fn attach_or_value(&self) -> Cow<'_, str> {
        match &self.inner {
            Url(url) => Cow::Borrowed(url.as_str()),
            FileId(file_id) => Cow::Borrowed(&file_id.0),
            Read(_) | File(_) | Bytes(_) => {
                const PREFIX: &str = "attach://";

                let id = self.id();
                let mut s = String::with_capacity(PREFIX.len() + id.len());
                s += PREFIX;
                s += id;

                Cow::Owned(s)
            }
        }
    }

    /// Takes the file name or tries to guess it based on file name in the path
    /// if `File.0`. Returns an empty string if couldn't guess.
    fn take_or_guess_filename(&mut self) -> Cow<'static, str> {
        self.file_name.take().unwrap_or_else(|| match &self.inner {
            File(path_to_file) => match path_to_file.file_name() {
                Some(name) => Cow::Owned(name.to_string_lossy().into_owned()),
                None => Cow::Borrowed(""),
            },
            _ => Cow::Borrowed(""),
        })
    }
}

impl fmt::Debug for InnerFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Read(_) => f.debug_struct("Read").finish_non_exhaustive(),
            File(path) => f.debug_struct("File").field("path", path).finish(),
            Bytes(bytes) if f.alternate() => f.debug_tuple("Memory").field(bytes).finish(),
            Bytes(_) => f.debug_struct("Memory").finish_non_exhaustive(),
            Url(url) => f.debug_tuple("Url").field(url).finish(),
            FileId(file_id) => f.debug_tuple("FileId").field(file_id).finish(),
        }
    }
}

impl Serialize for InputFile {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        self.attach_or_value().serialize(serializer)
    }
}

#[cfg(test)]
mod serialization_tests {
    use super::*;

    #[test]
    fn remote_file_values_are_borrowed_and_need_no_attachment_id() {
        let url: url::Url = "https://example.com/ёж?name=%2B".parse().unwrap();
        let file_id = r"file_🦀id";
        for (file, expected) in [
            (InputFile::url(url.clone()), url.as_str()),
            (InputFile::file_id(file_id.to_owned().into()), file_id),
        ] {
            assert!(matches!(file.attach_or_value(), Cow::Borrowed(value) if value == expected));
            assert_eq!(serde_json::to_value(&file).unwrap(), expected);
            assert!(!file.attachment_id_initialized());
        }
    }

    #[test]
    fn local_json_references_lazily_allocate_and_reuse_the_attachment_id() {
        for file in [
            InputFile::file("only-a-reference.txt"),
            InputFile::memory(&b"bytes"[..]),
            InputFile::read(&b"reader"[..]),
        ] {
            assert!(!file.attachment_id_initialized());
            let first = serde_json::to_value(&file).unwrap();
            assert!(file.attachment_id_initialized());
            assert_eq!(first, format!("attach://{}", file.id()));
            assert_eq!(serde_json::to_value(&file).unwrap(), first);
        }
    }
}

// internal api

#[cfg(not(all(
    target_arch = "wasm32",
    any(
        target_os = "unknown",
        target_os = "none",
        all(target_os = "emscripten", feature = "workers")
    )
)))]
impl InputFile {
    pub(crate) async fn into_part(mut self) -> io::Result<Option<Part>> {
        let filename = self.take_or_guess_filename();
        let part = match self.inner {
            Url(_) | FileId(_) => return Ok(None),
            File(path) => {
                let file = tokio::fs::File::open(path).await?;
                Part::stream(Body::wrap_stream(FramedRead::new(file, BytesDecoder)))
                    .file_name(filename)
            }
            Bytes(data) => Part::stream(data).file_name(filename),
            Read(read) => read.into_part(filename).await,
        };
        Ok(Some(part))
    }
}

#[cfg(all(
    target_arch = "wasm32",
    any(
        target_os = "unknown",
        target_os = "none",
        all(target_os = "emscripten", feature = "workers")
    )
))]
impl InputFile {
    pub(crate) fn into_fetch_part(mut self) -> io::Result<Option<Part>> {
        let filename = self.take_or_guess_filename();
        match self.inner {
            // These sources were serialized as direct values, not attach references.
            Url(_) | FileId(_) => Ok(None),
            Bytes(data) => Ok(Some(Part::stream(data).file_name(filename))),
            File(_) | Read(_) => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "the WebAssembly Fetch transport requires InputFile::memory for uploads",
            )),
        }
    }
}

/// Adaptor for `AsyncRead` that allows cloning and converting to
/// `multipart/form-data`.
#[derive(Clone)]
struct Read {
    inner: Arc<TakeCell<dyn AsyncRead + Send + Unpin>>,
    #[cfg(not(all(
        target_arch = "wasm32",
        any(
            target_os = "unknown",
            target_os = "none",
            all(target_os = "emscripten", feature = "workers")
        )
    )))]
    outcome: Arc<watch::Sender<Option<SharedReadOutcome>>>,
}

#[cfg(not(all(
    target_arch = "wasm32",
    any(
        target_os = "unknown",
        target_os = "none",
        all(target_os = "emscripten", feature = "workers")
    )
)))]
#[derive(Clone)]
enum SharedReadOutcome {
    Ready(Arc<Vec<Bytes>>),
    Failed(Arc<io::Error>),
    Cancelled,
}

/// The sole owner of the reader must publish an outcome even if dropped
/// mid-read.
#[cfg(not(all(
    target_arch = "wasm32",
    any(
        target_os = "unknown",
        target_os = "none",
        all(target_os = "emscripten", feature = "workers")
    )
)))]
struct PublishReadOutcome<'a>(Option<&'a watch::Sender<Option<SharedReadOutcome>>>);

#[cfg(not(all(
    target_arch = "wasm32",
    any(
        target_os = "unknown",
        target_os = "none",
        all(target_os = "emscripten", feature = "workers")
    )
)))]
impl PublishReadOutcome<'_> {
    fn finish(mut self, outcome: SharedReadOutcome) {
        if let Some(sender) = self.0.take() {
            sender.send_replace(Some(outcome));
        }
    }
}

#[cfg(not(all(
    target_arch = "wasm32",
    any(
        target_os = "unknown",
        target_os = "none",
        all(target_os = "emscripten", feature = "workers")
    )
)))]
impl Drop for PublishReadOutcome<'_> {
    fn drop(&mut self) {
        if let Some(sender) = self.0 {
            sender.send_replace(Some(SharedReadOutcome::Cancelled));
        }
    }
}

impl Read {
    fn new(it: Arc<TakeCell<dyn AsyncRead + Send + Unpin>>) -> Self {
        #[cfg(not(all(
            target_arch = "wasm32",
            any(
                target_os = "unknown",
                target_os = "none",
                all(target_os = "emscripten", feature = "workers")
            )
        )))]
        let (tx, _) = watch::channel(None);

        Self {
            inner: it,
            #[cfg(not(all(
                target_arch = "wasm32",
                any(
                    target_os = "unknown",
                    target_os = "none",
                    all(target_os = "emscripten", feature = "workers")
                )
            )))]
            outcome: Arc::new(tx),
        }
    }
}

#[cfg(not(all(
    target_arch = "wasm32",
    any(
        target_os = "unknown",
        target_os = "none",
        all(target_os = "emscripten", feature = "workers")
    )
)))]
impl Read {
    pub(crate) async fn into_part(mut self, filename: Cow<'static, str>) -> Part {
        let exclusive = ArcBox::<TakeCell<dyn AsyncRead + Send + Unpin>>::try_from(self.inner);
        self.inner = match exclusive {
            Ok(mut reader) => {
                // Check after acquiring unique ownership. A concurrent clone may have
                // finished reading and dropped its Arc just before the conversion.
                if !reader.is_taken_unsync() {
                    let stream = FramedRead::new(ExclusiveArcAsyncRead(reader), BytesDecoder);
                    return Part::stream(Body::wrap_stream(stream)).file_name(filename);
                }
                reader.into()
            }
            Err(shared) => shared,
        };

        // Slow path: either wait until someone will read the whole `dyn AsyncRead` into
        // a buffer, or be the one who reads
        let body = self.into_shared_body().await;

        Part::stream(body).file_name(filename)
    }

    async fn into_shared_body(self) -> Body {
        let error = match self.shared_outcome().await {
            SharedReadOutcome::Ready(chunks) => {
                let mut i = 0;
                let iter = iter::from_fn(move || {
                    let chunk = chunks.get(i)?.clone();
                    i += 1;
                    Some(Ok::<_, Infallible>(chunk))
                });
                return Body::wrap_stream(stream::iter(iter));
            }
            SharedReadOutcome::Failed(err) => err,
            SharedReadOutcome::Cancelled => {
                Arc::new(io::Error::new(io::ErrorKind::Interrupted, "shared file read cancelled"))
            }
        };
        Body::wrap_stream(stream::iter([Err::<Bytes, _>(error)]))
    }

    async fn shared_outcome(self) -> SharedReadOutcome {
        // Taking the reader is the exclusive transition from pending to reading.
        // The channel holds only terminal outcomes, so a late clone sees the same
        // result as a clone already waiting for it.
        if let Some(mut reader) = self.inner.take() {
            let publish = PublishReadOutcome(Some(&self.outcome));
            const CHUNK: usize = 1024;

            let mut chunks = Vec::new();
            let mut bytes = BytesMut::with_capacity(CHUNK);
            let outcome = loop {
                match (&mut reader).read_buf(&mut bytes).await {
                    Ok(0) if bytes.len() < bytes.capacity() => {
                        chunks.push(bytes.freeze());
                        break SharedReadOutcome::Ready(Arc::new(chunks));
                    }
                    Ok(0) => {
                        chunks.push(bytes.freeze());
                        bytes = BytesMut::with_capacity(CHUNK);
                    }
                    Ok(_) => {}
                    Err(err) => break SharedReadOutcome::Failed(Arc::new(err)),
                }
            };
            publish.finish(outcome.clone());
            outcome
        } else {
            let mut receiver = self.outcome.subscribe();
            let terminal = receiver
                .wait_for(Option::is_some)
                .await
                .expect("the shared file keeps the outcome sender alive");
            terminal.clone().expect("wait_for only returns a terminal outcome")
        }
    }
}

/// Wrapper over an `ArcBox` that implements `AsyncRead`.
#[cfg(not(all(
    target_arch = "wasm32",
    any(
        target_os = "unknown",
        target_os = "none",
        all(target_os = "emscripten", feature = "workers")
    )
)))]
struct ExclusiveArcAsyncRead(ArcBox<TakeCell<dyn AsyncRead + Send + Unpin>>);

#[cfg(not(all(
    target_arch = "wasm32",
    any(
        target_os = "unknown",
        target_os = "none",
        all(target_os = "emscripten", feature = "workers")
    )
)))]
impl AsyncRead for ExclusiveArcAsyncRead {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut task::Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> task::Poll<io::Result<()>> {
        let Self(inner) = Pin::get_mut(self);
        let read: &mut (dyn AsyncRead + Unpin) = inner.get();
        Pin::new(read).poll_read(cx, buf)
    }
}

#[cfg(not(all(
    target_arch = "wasm32",
    any(
        target_os = "unknown",
        target_os = "none",
        all(target_os = "emscripten", feature = "workers")
    )
)))]
struct BytesDecoder;

#[cfg(not(all(
    target_arch = "wasm32",
    any(
        target_os = "unknown",
        target_os = "none",
        all(target_os = "emscripten", feature = "workers")
    )
)))]
impl Decoder for BytesDecoder {
    type Item = Bytes;
    type Error = io::Error;

    fn decode(&mut self, src: &mut BytesMut) -> Result<Option<Self::Item>, Self::Error> {
        if src.is_empty() {
            return Ok(None);
        }
        Ok(Some(src.split().freeze()))
    }
}

/// An internal trait that is used in expansion of `impl_payload!` used to work
/// with input-file-like things (`InputFile` itself, `Option<InputFile>`,
/// `InputSticker`)
pub(crate) trait InputFileLike {
    fn copy_into(&self, only_attachments: bool, into: &mut dyn FnMut(InputFile));
    fn move_into(&mut self, only_attachments: bool, into: &mut dyn FnMut(InputFile));

    // A false result means this carrier has not opted into typed planning.
    // The encoder must then discard the entire preflight, not use a partial plan.
    fn visit_file_refs<'a>(&'a self, _: &mut dyn FnMut(&'a InputFile)) -> bool {
        false
    }

    fn visit_files_mut(&mut self, _: &mut dyn FnMut(&mut InputFile)) {
        unreachable!("mutable traversal is only used after successful typed preflight")
    }
}

impl InputFileLike for InputFile {
    fn copy_into(&self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        if !only_attachments || self.needs_attach() {
            into(self.clone());
        }
    }

    fn move_into(&mut self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        if !only_attachments || self.needs_attach() {
            into(self.take());
        }
    }

    fn visit_file_refs<'a>(&'a self, visit: &mut dyn FnMut(&'a InputFile)) -> bool {
        visit(self);
        true
    }

    fn visit_files_mut(&mut self, visit: &mut dyn FnMut(&mut InputFile)) {
        visit(self);
    }
}

impl<T: InputFileLike> InputFileLike for Option<T> {
    fn copy_into(&self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        if let Some(this) = self {
            this.copy_into(only_attachments, into)
        }
    }

    fn move_into(&mut self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        if let Some(this) = self {
            this.move_into(only_attachments, into)
        }
    }

    fn visit_file_refs<'a>(&'a self, visit: &mut dyn FnMut(&'a InputFile)) -> bool {
        self.as_ref().is_none_or(|value| value.visit_file_refs(visit))
    }

    fn visit_files_mut(&mut self, visit: &mut dyn FnMut(&mut InputFile)) {
        if let Some(value) = self {
            value.visit_files_mut(visit);
        }
    }
}

impl<T: InputFileLike> InputFileLike for Vec<T> {
    fn copy_into(&self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        for value in self {
            value.copy_into(only_attachments, into);
        }
    }

    fn move_into(&mut self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        for value in self {
            value.move_into(only_attachments, into);
        }
    }

    fn visit_file_refs<'a>(&'a self, visit: &mut dyn FnMut(&'a InputFile)) -> bool {
        self.iter().all(|value| value.visit_file_refs(visit))
    }

    fn visit_files_mut(&mut self, visit: &mut dyn FnMut(&mut InputFile)) {
        for value in self {
            value.visit_files_mut(visit);
        }
    }
}

impl InputFileLike for InputSticker {
    fn copy_into(&self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        self.visit_file_refs(&mut |file| file.copy_into(only_attachments, into));
    }

    fn move_into(&mut self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        self.visit_files_mut(&mut |file| file.move_into(only_attachments, into));
    }

    fn visit_file_refs<'a>(&'a self, visit: &mut dyn FnMut(&'a InputFile)) -> bool {
        self.sticker.visit_file_refs(visit)
    }

    fn visit_files_mut(&mut self, visit: &mut dyn FnMut(&mut InputFile)) {
        self.sticker.visit_files_mut(visit);
    }
}

#[cfg(not(all(
    target_arch = "wasm32",
    any(
        target_os = "unknown",
        target_os = "none",
        all(target_os = "emscripten", feature = "workers")
    )
)))]
#[cfg(test)]
mod tests {
    use std::future::Future as _;

    use super::*;
    use std::{future::poll_fn, task::Poll};
    use tokio::io::AsyncWriteExt;

    #[tokio::test]
    async fn shared_reader_preserves_bytes_for_each_consumer() {
        let (reader, mut writer) = tokio::io::duplex(64);
        let shared = Read::new(Arc::new(TakeCell::new(reader)));
        let payload: Vec<_> = (0..3073).map(|i| (i % 251) as u8).collect();
        let (first, second, ()) =
            tokio::join!(shared.clone().shared_outcome(), shared.clone().shared_outcome(), async {
                writer.write_all(&payload).await.unwrap();
                writer.shutdown().await.unwrap();
            });

        let SharedReadOutcome::Ready(first) = first else { panic!("first read failed") };
        let SharedReadOutcome::Ready(second) = second else { panic!("second read failed") };
        let SharedReadOutcome::Ready(late) = shared.shared_outcome().await else {
            panic!("late read failed")
        };
        assert!(Arc::ptr_eq(&first, &second));
        assert!(Arc::ptr_eq(&first, &late));
        assert_eq!(first.concat(), payload);
    }

    #[tokio::test]
    async fn removed_local_upload_is_reported_as_not_found() {
        use crate::{prelude::*, RequestError};

        let path =
            std::env::temp_dir().join(format!("teloxide-upload-{}.bin", uuid::Uuid::new_v4()));
        tokio::fs::write(&path, b"local data").await.unwrap();
        tokio::fs::remove_file(&path).await.unwrap();

        let bot = Bot::new("offline-test").set_api_url("http://127.0.0.1:1".parse().unwrap());
        let request = bot.send_document(InputFile::file(&path)).chat_id(ChatId(42));
        for error in [request.send_ref().await.unwrap_err(), request.send().await.unwrap_err()] {
            assert!(
                matches!(error, RequestError::Io(ref io) if io.kind() == io::ErrorKind::NotFound)
            );
        }
    }

    #[tokio::test]
    async fn reader_parts_preserve_binary_bytes_in_reqwest() {
        use http_body_util::BodyExt as _;
        use reqwest::multipart::Form;

        let bytes = (0..(2 * 1024 + 17)).map(|i| (i % 251) as u8).collect::<Vec<_>>();
        let single = InputFile::read(io::Cursor::new(bytes.clone())).file_name("single.bin");
        let shared = InputFile::read(io::Cursor::new(bytes.clone())).file_name("shared.bin");
        let late = shared.clone();
        let (first, second) = tokio::join!(shared.clone().into_part(), shared.into_part());
        // The last clone is now the sole owner of an already consumed reader.
        // It must use the retained result, rather than stream from EOF.
        let late = late.into_part().await.unwrap().unwrap();
        let form = Form::new()
            .part("single", single.into_part().await.unwrap().unwrap())
            .part("first", first.unwrap().unwrap())
            .part("second", second.unwrap().unwrap())
            .part("late", late);
        let mut request = reqwest::Client::new()
            .post("http://localhost.invalid")
            .multipart(form)
            .build()
            .unwrap();
        let body = request.body_mut().take().unwrap().collect().await.unwrap().to_bytes();
        assert_eq!(body.windows(bytes.len()).filter(|window| *window == bytes).count(), 4);
    }

    #[tokio::test]
    async fn reader_body_distinguishes_eof_from_io_failure() {
        use http_body_util::BodyExt as _;

        struct Reader {
            chunks: std::collections::VecDeque<&'static [u8]>,
            fail: bool,
        }

        impl AsyncRead for Reader {
            fn poll_read(
                mut self: Pin<&mut Self>,
                _: &mut task::Context<'_>,
                buf: &mut ReadBuf<'_>,
            ) -> Poll<io::Result<()>> {
                if let Some(chunk) = self.chunks.pop_front() {
                    buf.put_slice(chunk);
                    Poll::Ready(Ok(()))
                } else if std::mem::take(&mut self.fail) {
                    Poll::Ready(Err(io::Error::other("fixture read failure")))
                } else {
                    Poll::Ready(Ok(()))
                }
            }
        }

        for (chunks, fail, expected) in [
            (
                vec![b"sample-".as_slice(), b"payload".as_slice()],
                false,
                b"sample-payload".as_slice(),
            ),
            (vec![], true, b"".as_slice()),
            (vec![b"sample-".as_slice()], true, b"sample-".as_slice()),
        ] {
            let part = InputFile::read(Reader { chunks: chunks.into(), fail })
                .file_name("sample.bin")
                .into_part()
                .await
                .unwrap()
                .unwrap();
            let form = reqwest::multipart::Form::new().part("document", part);
            // Build and consume the multipart body in-process; never send it.
            let mut request = reqwest::Client::new()
                .post("http://localhost.invalid")
                .multipart(form)
                .build()
                .unwrap();
            let mut body = request.body_mut().take().unwrap();
            let mut bytes = Vec::new();
            let result = loop {
                match body.frame().await {
                    Some(Ok(frame)) => {
                        if let Ok(data) = frame.into_data() {
                            bytes.extend_from_slice(&data);
                        }
                    }
                    Some(Err(error)) => break Err(error),
                    None => break Ok(()),
                }
            };
            if fail {
                let error = result.unwrap_err();
                let mut source: Option<&(dyn std::error::Error + 'static)> = Some(&error);
                let read_error = loop {
                    let error = source.expect("stream read error must remain in the source chain");
                    if let Some(io) = error.downcast_ref::<io::Error>() {
                        break io;
                    }
                    source = error.source();
                };
                assert_eq!(read_error.kind(), io::ErrorKind::Other);
                assert_eq!(read_error.to_string(), "fixture read failure");
            } else {
                result.unwrap();
            }
            if expected.is_empty() {
                assert!(!bytes.windows(7).any(|window| window == b"sample-"));
            } else {
                assert_eq!(
                    bytes.windows(expected.len()).filter(|window| *window == expected).count(),
                    1
                );
            }
        }
    }

    #[tokio::test]
    async fn shared_reader_publishes_one_io_error() {
        struct BrokenReader;
        impl AsyncRead for BrokenReader {
            fn poll_read(
                self: Pin<&mut Self>,
                _: &mut task::Context<'_>,
                _: &mut ReadBuf<'_>,
            ) -> Poll<io::Result<()>> {
                Poll::Ready(Err(io::Error::new(io::ErrorKind::InvalidData, "test reader error")))
            }
        }

        let shared = Read::new(Arc::new(TakeCell::new(BrokenReader)));
        let (first, second) =
            tokio::join!(shared.clone().shared_outcome(), shared.shared_outcome());

        let SharedReadOutcome::Failed(first) = first else { panic!("missing I/O error") };
        let SharedReadOutcome::Failed(second) = second else { panic!("missing shared I/O error") };
        assert_eq!(first.kind(), io::ErrorKind::InvalidData);
        assert!(Arc::ptr_eq(&first, &second));
    }

    #[tokio::test]
    async fn cancelled_read_publishes_a_terminal_outcome() {
        let (reader, _writer) = tokio::io::duplex(64);
        let shared = Read::new(Arc::new(TakeCell::new(reader)));
        let mut owner = Box::pin(shared.clone().shared_outcome());
        let mut waiting = Box::pin(shared.clone().shared_outcome());

        poll_fn(|cx| {
            assert!(owner.as_mut().poll(cx).is_pending());
            assert!(waiting.as_mut().poll(cx).is_pending());
            Poll::Ready(())
        })
        .await;
        drop(owner);

        // Drive the already registered observer and a newly subscribed clone.
        let (already_waiting, late) =
            tokio::time::timeout(std::time::Duration::from_secs(2), async {
                tokio::join!(waiting, shared.shared_outcome())
            })
            .await
            .expect("shared file outcomes must not remain pending");
        assert!(matches!(already_waiting, SharedReadOutcome::Cancelled));
        assert!(matches!(late, SharedReadOutcome::Cancelled));
    }

    #[tokio::test]
    async fn shared_reader_preserves_zero_and_boundary_sizes() {
        // #396: zero-length and exact chunk-boundary payloads were not
        // pinned before. Every consumer (simultaneous and late) must see
        // the exact bytes and the same retained outcome.
        for size in [0_usize, 1023, 1024, 1025] {
            let payload: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
            let shared = Read::new(Arc::new(TakeCell::new(io::Cursor::new(payload.clone()))));
            let (first, second) =
                tokio::join!(shared.clone().shared_outcome(), shared.clone().shared_outcome());
            let SharedReadOutcome::Ready(first) = first else { panic!("size {size}") };
            let SharedReadOutcome::Ready(second) = second else { panic!("size {size}") };
            let SharedReadOutcome::Ready(late) = shared.shared_outcome().await else {
                panic!("size {size}")
            };
            assert!(Arc::ptr_eq(&first, &second), "size {size}");
            assert!(Arc::ptr_eq(&first, &late), "size {size}");
            assert_eq!(first.concat(), payload, "size {size}");
        }
    }

    /// #396 measurement harness (not a correctness gate): reports chunk
    /// count and median elapsed times (median of 5) of
    /// - `shared_first`: production `shared_outcome` (first/shared read),
    /// - `shared_replay`: a second `shared_outcome` on a clone after the
    ///   terminal outcome is published (watch `wait_for` + outcome clone),
    /// - `shared_late`: a further late clone, same replay path,
    /// - `exclusive_stream`: single-owner `InputFile::into_part` streaming path
    ///   (`FramedRead` + `BytesDecoder`, as in
    ///   `reader_parts_preserve_binary_bytes_in_reqwest`), drained frame by
    ///   frame without retaining payload bytes in this harness.
    /// over Cursor, short-read (64 B/poll), and File sources, plus a
    /// gated-duplex TTFB probe (see below). Run explicitly:
    /// `cargo test -p teloxide-core --release --lib shared_reader_chunk_matrix
    /// -- --ignored --nocapture`
    ///
    /// Measured outcome (2026-12-15, debug profile, median of 5):
    /// chunks == 1 for every size (0..16 MiB) and reader. Under the
    /// lockfile-pinned tokio 1.54.1 / bytes 1.12.2, `read_buf` polls via
    /// `BytesMut::chunk_mut`, which reserves more capacity when full
    /// (`remaining_mut` for `BytesMut` is not capacity-based), so the
    /// buffer grows as one amortized `BytesMut` and the
    /// freeze-at-capacity branch is effectively unreachable; `CHUNK`
    /// is only the initial capacity. Note chunks == 1 does not mean one
    /// allocation: geometric realloc copies (transient old+new peak)
    /// happen during growth, and allocation counts / peak live bytes
    /// were not instrumented here.
    ///
    /// Raw medians, CHUNK=1 KiB vs 16 KiB (debug; 1 MiB / 16 MiB):
    /// cursor 17.9µs/3.43ms vs 35.9µs/3.88ms; short64
    /// 1.03ms/20.4ms vs 2.12ms/19.2ms; file 405µs/3.77ms vs
    /// 268µs/5.17ms — mixed, no consistent benefit, so the production
    /// tuning is unchanged.
    ///
    /// Release profile (2026-12-15, this machine, median of 5, growth
    /// model as committed; chunks == 1 at every size/reader):
    ///
    /// size | shared_first cursor/short64/file | exclusive_stream
    /// cursor/short64/file 0 | 260ns/271ns/9.24µs | 2.56µs/2.00µs/12.9µs
    /// 1023 | 291ns/391ns/16.0µs | 2.08µs/3.25µs/19.2µs
    /// 1024 | 331ns/662ns/15.8µs | 2.06µs/3.18µs/19.2µs
    /// 1025 | 390ns/481ns/23.1µs | 1.95µs/3.22µs/19.3µs
    /// 64KiB | 3.81µs/7.60µs/74.7µs | 3.87µs/82.0µs/84.1µs
    /// 1MiB | 27.2µs/109.7µs/226.9µs | 46.5µs/1.289ms/1.252ms
    /// 16MiB | 7.82ms/9.81ms/6.44ms | 1.63ms/22.28ms/10.43ms
    ///
    /// Exclusive streaming retained bytes in the shared sense are 0 by
    /// construction (no `SharedReadOutcome` is produced; see `run_once`),
    /// but note exclusive_stream includes reqwest multipart framing and
    /// harness frame draining, so it is not directly comparable to
    /// shared_first as a pure read cost; for short64 it is slower at
    /// every size (per-64B frames through `FramedRead`).
    ///
    /// Replay/late (`shared_replay`/`shared_late`, same
    /// `wait_for` + `SharedReadOutcome::clone` path, i.e. an `Arc` clone
    /// of `Arc<Vec<Bytes>>`): replay medians 120–140ns at ≤64KiB,
    /// 140–271ns at 1MiB, 1.34–1.87µs at 16MiB. Late medians match
    /// replay at ≤1MiB (0.30–0.33µs cursor/short64, ~1.0–1.5µs file) but
    /// were elevated and highly variable at 16MiB for cursor/short64 in
    /// growth runs (0.17–2.8ms across runs; file ~4µs; the candidate run
    /// below showed 1.2µs at 16MiB cursor). The identical code path
    /// measuring ~2µs immediately before it (`shared_replay`) shows this
    /// is post-streaming harness/scheduling noise at 16MiB, not the cost
    /// of cloning the outcome `Arc`; do not quote late@16MiB as replay
    /// cost.
    ///
    /// Bounded-chunking candidate (temporary production change to a fixed
    /// `[0u8; 16*1024]` scratch filled via `read()`, measured in release,
    /// then REVERTED before commit; production is unchanged):
    /// shared_first medians cursor/short64/file — 0: 551ns/501ns/8.98µs;
    /// 1023: 661ns/1.42µs/10.8µs; 1024: 621ns/1.17µs/11.2µs;
    /// 1025: 631ns/1.32µs/10.8µs; 64KiB: 2.77µs/50.1µs/30.0µs;
    /// 1MiB: 30.8µs/512.6µs/701µs; 16MiB: 2.49ms/12.71ms/13.86ms.
    /// Chunk counts were ceil(size/16KiB) for Cursor/File (4/64/1024 at
    /// 64KiB/1MiB/16MiB) but ceil(size/64) for short64 (one chunk per
    /// `read()` return: 1024/16384/262144), because `read()` returns
    /// after a short poll without filling the scratch buffer. Verdict:
    /// mixed, not a decisive win — faster for Cursor at 64KiB/16MiB,
    /// slower for File at 1MiB/16MiB (226.9µs→701µs and 6.4ms→13.9ms vs the
    /// growth run above; separate runs, warm variance is large) and
    /// slower at every size ≥64KiB for short64, with chunk-count
    /// explosion there. A bounded variant that accumulates short reads
    /// until 16KiB before freezing was NOT measured; see residual below.
    ///
    /// Allocations/peaks (analytic from the pinned bytes 1.12.2 source,
    /// not instrumented here; only chunk counts and times above were
    /// measured): `BytesMut::chunk_mut` calls `reserve(64)` only when
    /// full, and the Vec-backed `reserve_inner` delegates to
    /// `Vec::reserve`, whose geometric growth doubles capacity
    /// (1KiB, 2KiB, 4KiB, …). Growth model: data realloc count ≈
    /// ceil(log2(size/1024)) for size>1024 (1MiB: 10, 16MiB: 14), plus
    /// one extra EOF-probe realloc when size exactly equals the final
    /// capacity (exact powers of two ≥1024: 1MiB→11, 16MiB→15 total);
    /// total realloc copy work <2×size. Transient peak during a realloc
    /// is old+new = 3C where C is the largest power of two < size
    /// (C>size/2), i.e. in (1.5×size, 3×size), and exactly 3×size for
    /// the EOF-probe realloc at exact powers of two. Retained after
    /// `freeze`: live len = size in one chunk, but allocation capacity
    /// is the final power-of-two capacity in [size, 2×size) (2×size when
    /// the EOF probe doubled an exact-power size). Bounded candidate:
    /// retained live = size, transient peak ≈ size+16KiB scratch, no
    /// realloc copies, at the cost of one allocation per chunk (exact
    /// `copy_from_slice` size, analytic) — which for short64 means
    /// ceil(size/64) allocations/chunks retained.
    ///
    /// TTFB (full-buffering contract, unchanged): in shared mode the
    /// first body byte is emitted only after the terminal outcome,
    /// because `into_part` awaits `shared_outcome` before constructing
    /// the body; the gated-duplex probe in this harness confirms it on
    /// every run (`shared_ready_before_eof=false` with a full 4KiB
    /// already buffered and the writer still open), so shared TTFB ≥
    /// the full shared_first read time in the table above. Exclusive
    /// mode constructs its `Part` without reading and emitted its first
    /// content frame before EOF in the same probe
    /// (`exclusive_ready_before_eof=true`,
    /// `exclusive_first_content_frame_before_eof=true`); no numeric
    /// exclusive TTFB median is claimed (first-poll readiness only).
    ///
    /// Disposition: production unchanged (candidate reverted before
    /// commit). Residuals explicit: (1) growth-model peak/retained
    /// capacity and realloc counts are analytic from the bytes source,
    /// not allocator-instrumented; (2) an accumulate-until-16KiB bounded
    /// variant (which would fix the short64 chunk explosion) was not
    /// measured — the measured candidate is the literal `read()` loop;
    /// (3) exclusive TTFB is readiness-only, no median; (4) all numbers
    /// are single-machine medians-of-5 with large run-to-run variance
    /// at 16MiB/File, so cross-run ratios (candidate vs growth) are
    /// indicative, not precise.
    #[tokio::test]
    #[ignore = "measurement harness for #396; run explicitly"]
    async fn shared_reader_chunk_matrix() {
        use http_body_util::BodyExt as _;

        struct ShortReader2 {
            data: Vec<u8>,
            pos: usize,
            max: usize,
        }
        impl AsyncRead for ShortReader2 {
            fn poll_read(
                mut self: Pin<&mut Self>,
                _: &mut task::Context<'_>,
                buf: &mut ReadBuf<'_>,
            ) -> Poll<io::Result<()>> {
                let remaining = &self.data[self.pos..];
                let n = remaining.len().min(buf.remaining()).min(self.max);
                buf.put_slice(&remaining[..n]);
                self.pos += n;
                Poll::Ready(Ok(()))
            }
        }

        fn median(samples: &[u128]) -> u128 {
            let mut sorted = samples.to_vec();
            sorted.sort_unstable();
            sorted[sorted.len() / 2]
        }

        // One repetition over all four phases for a fresh reader of type `R`.
        // Returns (shared_first, shared_replay, shared_late, exclusive, chunks).
        async fn run_once<R>(
            client: &reqwest::Client,
            make: impl Fn() -> R,
            payload: &[u8],
        ) -> (u128, u128, u128, u128, usize)
        where
            R: AsyncRead + Send + Unpin + 'static,
        {
            use http_body_util::BodyExt as _;
            let shared = Read::new(Arc::new(TakeCell::new(make())));
            let replay = shared.clone();
            let late = shared.clone();

            let started = std::time::Instant::now();
            let outcome = shared.shared_outcome().await;
            let shared_ns = started.elapsed().as_nanos();
            let SharedReadOutcome::Ready(first) = outcome else { panic!("shared read failed") };
            let chunks = first.len();

            let started = std::time::Instant::now();
            let outcome = replay.shared_outcome().await;
            let replay_ns = started.elapsed().as_nanos();
            let SharedReadOutcome::Ready(second) = outcome else { panic!("replay failed") };
            assert!(Arc::ptr_eq(&first, &second), "replay must clone the retained Arc");

            let started = std::time::Instant::now();
            let outcome = late.shared_outcome().await;
            let late_ns = started.elapsed().as_nanos();
            let SharedReadOutcome::Ready(late_arc) = outcome else { panic!("late failed") };
            assert!(Arc::ptr_eq(&first, &late_arc), "late clone must clone the retained Arc");
            // Content verification last: `concat` copies the whole payload
            // and would pollute the replay/late timings above.
            assert_eq!(first.concat(), payload);

            // Exclusive single-owner path: `Read::into_part` takes the
            // exclusive branch and wraps the reader in `FramedRead`; no
            // `SharedReadOutcome` (and no `Arc<Vec<Bytes>>`) is produced,
            // so bytes retained by this path after draining are 0 by
            // construction (asserted structurally here: the value driven
            // below is a streaming `Part` body, frames are dropped as
            // they arrive, and only a byte count is kept).
            let started = std::time::Instant::now();
            let part = InputFile::read(make())
                .file_name("bench.bin")
                .into_part()
                .await
                .unwrap()
                .expect("reader has a part");
            let mut request = client
                .post("http://localhost.invalid")
                .multipart(reqwest::multipart::Form::new().part("file", part))
                .build()
                .unwrap();
            let mut body = request.body_mut().take().expect("request body");
            let mut streamed = 0_usize;
            while let Some(frame) = body.frame().await {
                let frame = frame.expect("body frame");
                if let Ok(data) = frame.into_data() {
                    streamed += data.len();
                }
            }
            let exclusive_ns = started.elapsed().as_nanos();
            assert!(streamed >= payload.len(), "exclusive stream shorter than payload");

            (shared_ns, replay_ns, late_ns, exclusive_ns, chunks)
        }

        let client = reqwest::Client::new();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-tmp-396");
        std::fs::create_dir_all(&dir).unwrap();

        for size in [0_usize, 1023, 1024, 1025, 64 * 1024, 1024 * 1024, 16 * 1024 * 1024] {
            let payload: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
            let path = dir.join(format!("payload-{size}.bin"));
            std::fs::write(&path, &payload).unwrap();
            for label in ["cursor", "short64", "file"] {
                let (mut shared_s, mut replay_s, mut late_s, mut exclusive_s) =
                    (Vec::new(), Vec::new(), Vec::new(), Vec::new());
                let mut chunks = 0_usize;
                for _ in 0..5 {
                    let path = path.clone();
                    let payload_ref: &[u8] = &payload;
                    let (shared_ns, replay_ns, late_ns, exclusive_ns, n) = match label {
                        "cursor" => {
                            run_once(&client, || io::Cursor::new(payload_ref.to_vec()), payload_ref)
                                .await
                        }
                        "short64" => {
                            run_once(
                                &client,
                                || ShortReader2 { data: payload_ref.to_vec(), pos: 0, max: 64 },
                                payload_ref,
                            )
                            .await
                        }
                        _ => {
                            run_once(
                                &client,
                                || tokio::fs::File::from_std(std::fs::File::open(&path).unwrap()),
                                &payload,
                            )
                            .await
                        }
                    };
                    shared_s.push(shared_ns);
                    replay_s.push(replay_ns);
                    late_s.push(late_ns);
                    exclusive_s.push(exclusive_ns);
                    chunks = n;
                }
                for (phase, samples) in [
                    ("shared_first", &shared_s),
                    ("shared_replay", &replay_s),
                    ("shared_late", &late_s),
                    ("exclusive_stream", &exclusive_s),
                ] {
                    eprintln!(
                        "shared_chunk_matrix,size={size},reader={label},phase={phase},\
                         chunks={chunks},median_ns={}",
                        median(samples)
                    );
                }
            }
        }

        // TTFB probe (documented full-buffering contract): with the writer
        // still open after a full 4 KiB payload is buffered in the duplex,
        // the shared `into_part` future must stay pending (no `Part`, hence
        // no body frame at all) until EOF publishes the terminal outcome,
        // while the exclusive `into_part` is ready immediately and its
        // first content frame is emitted before EOF.
        {
            let payload: Vec<u8> = (0..4096).map(|i| (i % 251) as u8).collect();

            let (reader, mut writer) = tokio::io::duplex(8192);
            writer.write_all(&payload).await.unwrap();
            let shared_file = InputFile::read(reader).file_name("gated.bin");
            let keepalive = shared_file.clone();
            let mut shared_fut = Box::pin(shared_file.into_part());
            let shared_ready_before_eof = poll_fn(|cx| match shared_fut.as_mut().poll(cx) {
                Poll::Ready(_) => Poll::Ready(true),
                Poll::Pending => Poll::Ready(false),
            })
            .await;
            assert!(!shared_ready_before_eof, "shared part must wait for the terminal outcome");
            writer.shutdown().await.unwrap();
            let part = shared_fut.await.unwrap().expect("reader part");
            let mut request = client
                .post("http://localhost.invalid")
                .multipart(reqwest::multipart::Form::new().part("file", part))
                .build()
                .unwrap();
            let mut body = request.body_mut().take().unwrap();
            let mut seen = Vec::new();
            while let Some(frame) = body.frame().await {
                if let Ok(data) = frame.expect("frame").into_data() {
                    seen.extend_from_slice(&data);
                }
            }
            assert_eq!(seen.windows(payload.len()).filter(|w| *w == payload.as_slice()).count(), 1);
            drop(keepalive);

            let (reader, mut writer) = tokio::io::duplex(8192);
            writer.write_all(&payload).await.unwrap();
            let mut exclusive_fut =
                Box::pin(InputFile::read(reader).file_name("gated.bin").into_part());
            // Capture the part from this single poll: awaiting the future
            // again afterwards would poll a completed future.
            let exclusive_part = poll_fn(|cx| match exclusive_fut.as_mut().poll(cx) {
                Poll::Ready(part) => Poll::Ready(Some(part)),
                Poll::Pending => Poll::Ready(None),
            })
            .await;
            let exclusive_ready_before_eof = exclusive_part.is_some();
            assert!(exclusive_ready_before_eof, "exclusive part is constructed without reading");
            let part = exclusive_part.expect("ready checked above").unwrap().expect("reader part");
            let mut request = client
                .post("http://localhost.invalid")
                .multipart(reqwest::multipart::Form::new().part("file", part))
                .build()
                .unwrap();
            let mut body = request.body_mut().take().unwrap();
            let mut seen = Vec::new();
            loop {
                // Single poll of the next frame: `None` here means the
                // stream is pending on the still-open writer, not ended.
                let mut frame_fut = Box::pin(body.frame());
                let polled = poll_fn(|cx| match frame_fut.as_mut().poll(cx) {
                    Poll::Ready(v) => Poll::Ready(Some(v)),
                    Poll::Pending => Poll::Ready(None),
                })
                .await;
                match polled {
                    Some(Some(frame)) => {
                        if let Ok(data) = frame.expect("frame").into_data() {
                            seen.extend_from_slice(&data);
                        }
                    }
                    _ => break,
                }
                // Stop once the (single) payload copy has been emitted:
                // pending-on-open-writer is the pre-EOF observation.
                if seen.windows(payload.len()).any(|w| w == payload.as_slice()) {
                    break;
                }
            }
            let exclusive_first_frame_before_eof =
                seen.windows(payload.len()).any(|w| w == payload.as_slice());
            assert!(exclusive_first_frame_before_eof, "exclusive content streamed before EOF");
            writer.shutdown().await.unwrap();
            drop(body);

            eprintln!(
                "shared_chunk_matrix,phase=ttfb_probe,\
                 shared_ready_before_eof={shared_ready_before_eof},\
                 exclusive_ready_before_eof={exclusive_ready_before_eof},\
                 exclusive_first_content_frame_before_eof={exclusive_first_frame_before_eof}"
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
