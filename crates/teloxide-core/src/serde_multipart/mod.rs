//! Module for serializing into `multipart/form-data`
//! ([`reqwest::multipart::Form`])
//!
//! [`reqwest::multipart::Form`]: reqwest::multipart::Form
//!
//! ## How it works
//!
//! You better not know...
//!
//! This whole module is an awful hack and we'll probably stop using it in next
//! versions (in favor of something less automatic, but more simple).

pub(crate) mod error;
mod multipart_policy;
mod serializers;

use std::{
    collections::HashSet,
    future::Future,
    sync::{Arc, Mutex},
};

use reqwest::multipart::Form;
use serde::Serialize;

use crate::{
    requests::MultipartPayload,
    types::{with_attach_recorder, AttachRecorder, InputFile},
};
use error::Error;
use serializers::MultipartSerializer;

/// Serializes given value into [`Form`] **taking all input files out**.
///
/// [`Form`]:  reqwest::multipart::Form
pub(crate) fn to_form<T>(val: &mut T) -> Result<impl Future<Output = Form>, Error>
where
    T: Serialize + MultipartPayload,
{
    let recorder: AttachRecorder = Arc::new(Mutex::new(Vec::new()));
    let form =
        with_attach_recorder(recorder.clone(), || val.serialize(MultipartSerializer::new()))?;
    let attachments = collect_attachments(|visit| val.move_files(visit));
    check_attach_correspondence(&recorder, &attachments)?;
    finish_form(form, attachments)
}

/// Serializes given value into [`Form`].
///
/// [`Form`]: reqwest::multipart::Form
pub(crate) fn to_form_ref<T: ?Sized>(val: &T) -> Result<impl Future<Output = Form>, Error>
where
    T: Serialize + MultipartPayload,
{
    let recorder: AttachRecorder = Arc::new(Mutex::new(Vec::new()));
    let form =
        with_attach_recorder(recorder.clone(), || val.serialize(MultipartSerializer::new()))?;
    let attachments = collect_attachments(|visit| val.copy_files(visit));
    check_attach_correspondence(&recorder, &attachments)?;
    finish_form(form, attachments)
}

/// Audit B4-D04: the multiset of `attach://` ids emitted during
/// serialization must exactly match the collected attachment ids —
/// a missed traversal field (dangling reference) or an extra traversal
/// (orphan part) is a typed error here instead of a silent wire bug.
fn check_attach_correspondence(
    recorder: &AttachRecorder,
    attachments: &[InputFile],
) -> Result<(), Error> {
    let mut recorded = recorder.lock().unwrap().clone();
    recorded.sort_unstable();
    let mut collected: Vec<String> =
        attachments.iter().filter(|f| f.needs_attach()).map(|f| f.id().to_owned()).collect();
    collected.sort_unstable();
    if recorded != collected {
        return Err(Error::Custom(format!(
            "multipart attach correspondence mismatch: serialized {recorded:?} vs collected \
             {collected:?}"
        )));
    }
    Ok(())
}

fn collect_attachments<F>(traverse: F) -> Vec<InputFile>
where
    F: FnOnce(&mut dyn FnMut(InputFile)),
{
    let mut attachments = Vec::new();
    traverse(&mut |file| {
        if file.needs_attach() {
            if attachments.is_empty() {
                // Keep the original one-file reservation, but only when needed.
                attachments.reserve_exact(1);
            }
            attachments.push(file);
        }
    });
    attachments
}

fn finish_form(
    form: Form,
    attachments: Vec<InputFile>,
) -> Result<impl Future<Output = Form>, Error> {
    // Audit B4R-05: filenames reach the `Content-Disposition` header
    // verbatim; CR/LF in a filename is header injection. Reject before
    // any part is built (both cfg_paths share this validation).
    for file in &attachments {
        if file.has_unsafe_filename() {
            return Err(Error::Custom("InputFile filename contains CR/LF characters".to_owned()));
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
    {
        let mut form = form;
        let mut seen: HashSet<String> = HashSet::new();
        for file in attachments {
            let id = file.id().to_owned();
            // Audit B4-D03: one part per attachment id (first wins);
            // post-init clones share the id and must not duplicate parts.
            if !seen.insert(id.clone()) {
                continue;
            }
            if let Some(part) = file.into_fetch_part()? {
                form = form.part(id, part);
            }
        }
        Ok(std::future::ready(form))
    }
    #[cfg(not(all(
        target_arch = "wasm32",
        any(
            target_os = "unknown",
            target_os = "none",
            all(target_os = "emscripten", feature = "workers")
        )
    )))]
    Ok(append_attachments(form, attachments))
}

#[cfg(not(all(
    target_arch = "wasm32",
    any(
        target_os = "unknown",
        target_os = "none",
        all(target_os = "emscripten", feature = "workers")
    )
)))]
async fn append_attachments(mut form: Form, attachments: Vec<InputFile>) -> Form {
    let mut seen: HashSet<String> = HashSet::new();
    for file in attachments {
        let id = file.id().to_owned();
        // Audit B4-D03: one part per attachment id (first wins);
        // post-init clones share the id and must not duplicate parts.
        if !seen.insert(id.clone()) {
            continue;
        }
        if let Some(part) = file.into_part() {
            form = form.part(id, part.await);
        }
    }
    form
}

#[cfg(test)]
mod integration_tests;

#[cfg(test)]
mod tests {
    use tokio::fs::File;

    use super::{collect_attachments, to_form_ref};
    use crate::{
        payloads::{self, setters::*},
        types::{
            ChatId, InputFile, InputMedia, InputMediaAnimation, InputMediaAudio,
            InputMediaDocument, InputMediaPhoto, InputMediaVideo, InputSticker, MessageEntity,
            MessageEntityKind, ParseMode, StickerFormat, UserId,
        },
    };

    #[test]
    fn attachment_collection_reserves_only_for_uploads() {
        let remote_only = collect_attachments(|visit| {
            visit(InputFile::file_id("remote".into()));
            visit(InputFile::url("https://example.com/image.png".parse().unwrap()));
        });
        assert!(remote_only.is_empty());
        assert_eq!(remote_only.capacity(), 0);

        let one = collect_attachments(|visit| {
            visit(InputFile::file_id("remote".into()));
            visit(InputFile::memory(&b"first"[..]));
        });
        assert_eq!(one.capacity(), 1);
        assert!(!one[0].attachment_id_initialized());

        let first = InputFile::memory(&b"first"[..]);
        let second = InputFile::memory(&b"second"[..]);
        let ids = [first.id(), second.id(), first.id()];
        let files = collect_attachments(|visit| {
            visit(first.clone());
            visit(InputFile::file_id("remote".into()));
            visit(second.clone());
            visit(first.clone());
        });
        assert!(files.iter().all(InputFile::attachment_id_initialized));
        assert!(files.iter().map(InputFile::id).eq(ids));
    }

    proptest::proptest! {
        #![proptest_config(proptest::test_runner::Config {
            cases: 4096,
            rng_seed: proptest::test_runner::RngSeed::Fixed(0x450),
            ..proptest::test_runner::Config::default()
        })]

        #[test]
        fn attachment_collection_is_a_stable_filter(sequence in
            proptest::collection::vec(0_u8..8, 0..128)
        ) {
            let uploads: [_; 6] = std::array::from_fn(|_| InputFile::memory(&b"body"[..]));
            let reference: Vec<_> = sequence
                .iter()
                .filter_map(|&kind| uploads.get(usize::from(kind)).map(InputFile::id))
                .collect();
            let files = collect_attachments(|visit| {
                for &kind in &sequence {
                    match uploads.get(usize::from(kind)) {
                        Some(file) => visit(file.clone()),
                        None if kind == 6 => visit(InputFile::file_id("remote".into())),
                        None => visit(InputFile::url("https://example.com/remote".parse().unwrap())),
                    }
                }
            });
            proptest::prop_assert!(files.iter().map(InputFile::id).eq(reference.iter().copied()));
            proptest::prop_assert_eq!(files.capacity() == 0, reference.is_empty());
        }
    }

    // https://github.com/teloxide/teloxide/issues/473
    #[tokio::test]
    async fn issue_473() {
        to_form_ref(
            &payloads::SendPhoto::new(InputFile::file_id("0".into()))
                .chat_id(ChatId(0))
                .caption_entities([MessageEntity {
                    kind: MessageEntityKind::Url,
                    offset: 0,
                    length: 0,
                }]),
        )
        .unwrap()
        .await;
    }

    #[tokio::test]
    async fn test_send_media_group() {
        const CAPTION: &str = "caption";

        to_form_ref(&payloads::SendMediaGroup::new(
            ChatId(0),
            [
                InputMedia::Photo(
                    InputMediaPhoto::new(InputFile::file("../../media/teloxide-core-logo.png"))
                        .caption(CAPTION)
                        .parse_mode(ParseMode::MarkdownV2)
                        .caption_entities(entities()),
                ),
                InputMedia::Video(
                    InputMediaVideo::new(InputFile::file_id("17".into())).supports_streaming(true),
                ),
                InputMedia::Animation(
                    InputMediaAnimation::new(InputFile::read(
                        File::open("../../media/example.gif").await.unwrap(),
                    ))
                    .thumbnail(InputFile::read(
                        File::open("../../media/teloxide-core-logo.png").await.unwrap(),
                    ))
                    .duration(17),
                ),
                InputMedia::Audio(
                    InputMediaAudio::new(InputFile::url("https://example.com".parse().unwrap()))
                        .performer("a"),
                ),
                InputMedia::Document(InputMediaDocument::new(InputFile::memory(
                    &b"Hello world!"[..],
                ))),
            ],
        ))
        .unwrap()
        .await;
    }

    #[tokio::test]
    async fn test_add_sticker_to_set() {
        to_form_ref(&payloads::AddStickerToSet::new(
            UserId(0),
            "name",
            InputSticker {
                sticker: InputFile::file("../../media/teloxide-core-logo.png"),
                emoji_list: vec!["✈️⚙️".to_owned()],
                keywords: vec![],
                mask_position: None,
                format: StickerFormat::Static,
            },
        ))
        .unwrap()
        .await;
    }

    #[tokio::test]
    async fn test_send_animation() {
        to_form_ref(
            &payloads::SendAnimation::new(InputFile::file("../../media/teloxide-core-logo.png"))
                .chat_id(ChatId(0))
                .caption_entities(entities())
                .thumbnail(InputFile::read(
                    File::open("../../media/teloxide-core-logo.png").await.unwrap(),
                )),
        )
        .unwrap()
        .await;
    }

    fn entities() -> impl Iterator<Item = MessageEntity> {
        <_>::into_iter([
            MessageEntity::new(MessageEntityKind::Url, 0, 0),
            MessageEntity::new(MessageEntityKind::Pre { language: None }, 0, 0),
            MessageEntity::new(MessageEntityKind::Pre { language: Some(String::new()) }, 0, 0),
            MessageEntity::new(MessageEntityKind::Url, 0, 0),
            MessageEntity::new(
                MessageEntityKind::TextLink { url: "https://example.com".parse().unwrap() },
                0,
                0,
            ),
        ])
    }
}
