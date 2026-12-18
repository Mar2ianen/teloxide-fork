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

mod error;
pub(crate) mod multipart_policy;
mod serializers;

use std::future::Future;

use reqwest::multipart::Form;
use serde::Serialize;

use crate::{requests::MultipartPayload, types::InputFile};
use error::Error;
use serializers::MultipartSerializer;

/// Serializes given value into [`Form`] **taking all input files out**.
///
/// [`Form`]:  reqwest::multipart::Form
pub(crate) fn to_form<T>(val: &mut T) -> Result<impl Future<Output = std::io::Result<Form>>, Error>
where
    T: Serialize + MultipartPayload,
{
    let mut snapshot = val.prepare_multipart();
    let (form, attachments) = encode_owned(snapshot.as_mut().unwrap_or(val))?;
    finish_form(form, attachments)
}

/// Serializes given value into [`Form`].
///
/// [`Form`]: reqwest::multipart::Form
pub(crate) fn to_form_ref<T>(val: &T) -> Result<impl Future<Output = std::io::Result<Form>>, Error>
where
    T: Serialize + MultipartPayload,
{
    let (form, attachments) = match val.prepare_multipart() {
        Some(mut snapshot) => encode_owned(&mut snapshot)?,
        None => {
            let form = val.serialize(MultipartSerializer::new())?;
            let attachments = collect_attachments(|visit| val.copy_attachments(visit));
            (form, attachments)
        }
    };
    finish_form(form, attachments)
}

fn encode_owned<T>(val: &mut T) -> Result<(Form, Vec<InputFile>), Error>
where
    T: Serialize + MultipartPayload,
{
    let form = val.serialize(MultipartSerializer::new())?;
    let attachments = collect_attachments(|visit| val.move_attachments(visit));
    Ok((form, attachments))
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
) -> Result<impl Future<Output = std::io::Result<Form>>, Error> {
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
        for file in attachments {
            let id = file.id().to_owned();
            if let Some(part) =
                file.into_fetch_part().map_err(|_| Error::UnsupportedAttachmentSource)?
            {
                form = form.part(id, part);
            }
        }
        Ok(std::future::ready(Ok(form)))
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
async fn append_attachments(mut form: Form, attachments: Vec<InputFile>) -> std::io::Result<Form> {
    for file in attachments {
        let id = file.id().to_owned();
        if let Some(part) = file.into_part().await? {
            form = form.part(id, part);
        }
    }
    Ok(form)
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
            ChatId, InputFile, InputMediaPhoto, InputMediaVideo, InputSticker, MessageEntity,
            MessageEntityKind, StickerFormat, UserId,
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
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn test_send_media_group() {
        use crate::types::{InputMediaGroupItem, InputMediaLivePhoto};

        let mount = |bytes| InputFile::memory(bytes);
        let payload = payloads::SendMediaGroup::new(
            ChatId(0),
            [
                InputMediaGroupItem::Photo(InputMediaPhoto::new(mount(b"still".as_slice()))),
                InputMediaGroupItem::LivePhoto(InputMediaLivePhoto::new(
                    mount(b"motion".as_slice()),
                    mount(b"cover".as_slice()),
                )),
                InputMediaGroupItem::Video(InputMediaVideo::new(InputFile::file_id("17".into()))),
            ],
        );
        to_form_ref(&payload).unwrap().await.unwrap();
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
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn send_animation_preserves_nested_keyboard_and_optional_entities() {
        use crate::types::{InlineKeyboardButton, InlineKeyboardMarkup};
        use http_body_util::BodyExt as _;

        let markup = InlineKeyboardMarkup::new([
            [InlineKeyboardButton::callback("Next", "next-page")],
            [InlineKeyboardButton::url("Guide", "https://example.com/guide".parse().unwrap())],
        ]);
        let request = payloads::SendAnimation::new(InputFile::file_id("animation-id".into()))
            .chat_id(ChatId(42))
            .caption("Preview")
            .reply_markup(markup);

        for (request, expected_entities) in
            [(request.clone(), None), (request.caption_entities([]), Some("[]"))]
        {
            let form = to_form_ref(&request).unwrap().await.unwrap();
            let separator = format!("--{}", form.boundary());
            let mut request = reqwest::Client::new()
                .post("http://localhost.invalid")
                .multipart(form)
                .build()
                .unwrap();
            let bytes = request.body_mut().take().unwrap().collect().await.unwrap().to_bytes();
            let body = std::str::from_utf8(&bytes).unwrap();
            let fields = body
                .split(&separator)
                .filter_map(|part| part.split_once("\r\n\r\n"))
                .map(|(header, value)| (header, value.strip_suffix("\r\n").unwrap()))
                .collect::<Vec<_>>();
            let field = |key| {
                let name = format!("name=\"{key}\"");
                let mut matching = fields.iter().filter(|(header, _)| header.contains(&name));
                let value = matching.next().map(|(_, value)| *value);
                assert!(matching.next().is_none(), "duplicate field {key}");
                value
            };
            assert_eq!(field("animation"), Some("animation-id"));
            assert_eq!(field("caption"), Some("Preview"));
            assert_eq!(field("caption_entities"), expected_entities);
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(field("reply_markup").unwrap()).unwrap(),
                serde_json::json!({"inline_keyboard": [
                    [{"text": "Next", "callback_data": "next-page"}],
                    [{"text": "Guide", "url": "https://example.com/guide"}]
                ]})
            );
        }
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
        .await
        .unwrap();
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
