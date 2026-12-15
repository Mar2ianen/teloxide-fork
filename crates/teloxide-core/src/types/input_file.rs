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
    futures::{
        future::{ready, Either},
        stream,
    },
    rc_box::ArcBox,
    reqwest::Body,
    std::{convert::Infallible, future::Future, iter, pin::Pin, task},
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
    match url::Url::parse(&value) {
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
    /// The current serializer emits a part per visited upload, including
    /// repeated names. This is not a guarantee of server interpretation.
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
    pub(crate) fn into_part(mut self) -> Option<impl Future<Output = Part>> {
        let filename = self.take_or_guess_filename();

        match self.inner {
            // Url and FileId are serialized just as strings, they don't need additional parts
            Url(_) | FileId(_) => None,

            File(path_to_file) => {
                let fut = async {
                    let body = match tokio::fs::File::open(path_to_file).await {
                        Ok(file) => {
                            let file = FramedRead::new(file, BytesDecoder);

                            Body::wrap_stream(file)
                        }
                        Err(err) => {
                            // explicit type needed for `Bytes: From<?T>` in `wrap_stream`
                            let err = Err::<Bytes, _>(err);
                            Body::wrap_stream(stream::iter([err]))
                        }
                    };

                    Part::stream(body).file_name(filename)
                };

                Some(Either::Left(fut))
            }
            Bytes(data) => {
                let stream = Part::stream(data).file_name(filename);
                Some(Either::Right(Either::Left(ready(stream))))
            }
            Read(read) => Some(Either::Right(Either::Right(read.into_part(filename)))),
        }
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
}

impl<T> InputFileLike for Option<T>
where
    T: InputFileLike,
{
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
}

impl<T> InputFileLike for Vec<T>
where
    T: InputFileLike,
{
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
}

impl InputFileLike for InputSticker {
    fn copy_into(&self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        self.sticker.copy_into(only_attachments, into)
    }

    fn move_into(&mut self, only_attachments: bool, into: &mut dyn FnMut(InputFile)) {
        self.sticker.move_into(only_attachments, into)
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
    async fn reader_parts_preserve_binary_bytes_in_reqwest() {
        use http_body_util::BodyExt as _;
        use reqwest::multipart::Form;

        let bytes = (0..(2 * 1024 + 17)).map(|i| (i % 251) as u8).collect::<Vec<_>>();
        let single = InputFile::read(io::Cursor::new(bytes.clone())).file_name("single.bin");
        let shared = InputFile::read(io::Cursor::new(bytes.clone())).file_name("shared.bin");
        let late = shared.clone();
        let (first, second) =
            tokio::join!(shared.clone().into_part().unwrap(), shared.into_part().unwrap());
        // The last clone is now the sole owner of an already consumed reader.
        // It must use the retained result, rather than stream from EOF.
        let late = late.into_part().unwrap().await;
        let form = Form::new()
            .part("single", single.into_part().unwrap().await)
            .part("first", first)
            .part("second", second)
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
    /// count and median elapsed time of the production `shared_outcome`
    /// for the current chunk size, over Cursor, short-read, and File
    /// sources. Run explicitly:
    /// `cargo test -p teloxide-core --lib shared_reader_chunk_matrix --
    /// --ignored --nocapture`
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
    #[tokio::test]
    #[ignore = "measurement harness for #396; run explicitly"]
    async fn shared_reader_chunk_matrix() {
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
        for size in [0_usize, 1023, 1024, 1025, 64 * 1024, 1024 * 1024, 16 * 1024 * 1024] {
            let payload: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
            for (label, make) in [("cursor", 0_usize), ("short64", 64), ("file", usize::MAX)] {
                let mut samples = Vec::new();
                let mut chunks = 0_usize;
                for _ in 0..5 {
                    let shared = if make == 0 {
                        Read::new(Arc::new(TakeCell::new(io::Cursor::new(payload.clone()))))
                    } else if make == usize::MAX {
                        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                            .join("target/test-tmp-396");
                        std::fs::create_dir_all(&dir).unwrap();
                        let path = dir.join(format!("payload-{size}.bin"));
                        std::fs::write(&path, &payload).unwrap();
                        let file = tokio::fs::File::open(&path).await.unwrap();
                        Read::new(Arc::new(TakeCell::new(file)))
                    } else {
                        Read::new(Arc::new(TakeCell::new(ShortReader2 {
                            data: payload.clone(),
                            pos: 0,
                            max: make,
                        })))
                    };
                    let started = std::time::Instant::now();
                    let outcome = shared.shared_outcome().await;
                    samples.push(started.elapsed().as_nanos());
                    let SharedReadOutcome::Ready(chunks_arc) = outcome else {
                        panic!("read failed")
                    };
                    chunks = chunks_arc.len();
                    assert_eq!(chunks_arc.concat(), payload);
                }
                samples.sort_unstable();
                eprintln!(
                    "shared_chunk_matrix,size={size},reader={label},chunks={chunks},median_ns={}",
                    samples[samples.len() / 2]
                );
            }
        }
        let _ = std::fs::remove_dir_all(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-tmp-396"),
        );
    }
}
