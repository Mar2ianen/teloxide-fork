//! Multipart conformance enumeration (audit B2-D01/B2R-01, Batch C):
//! every `Bot` assoc type whose payload can carry a new file upload
//! must be a `MultipartRequest`, and every `MultipartPayload` payload
//! must be reachable as multipart through `Bot`. The two ephemeral
//! edit methods are known mismatches against the current generator
//! output and are pinned ignored until the new codegen lands —
//! un-ignore them there and this test must pass unchanged.

use teloxide_core::{
    requests::{JsonRequest, MultipartRequest, Requester},
    Bot,
};

trait AssertMultipartRequest {}
impl<P> AssertMultipartRequest for MultipartRequest<P> {}

trait AssertJsonRequest {}
impl<P> AssertJsonRequest for JsonRequest<P> {}

fn assert_multipart<T: AssertMultipartRequest>() {}
fn assert_json<T: AssertJsonRequest>() {}

#[test]
fn bot_multipart_assoc_types_are_multipart_requests() {
    assert_multipart::<<Bot as Requester>::AddStickerToSet>();
    assert_multipart::<<Bot as Requester>::AnswerGuestQuery>();
    assert_multipart::<<Bot as Requester>::AnswerInlineQuery>();
    assert_multipart::<<Bot as Requester>::AnswerWebAppQuery>();
    assert_multipart::<<Bot as Requester>::CreateNewStickerSet>();
    assert_multipart::<<Bot as Requester>::EditMessageMedia>();
    assert_multipart::<<Bot as Requester>::EditMessageMediaInline>();
    assert_multipart::<<Bot as Requester>::EditMessageText>();
    assert_multipart::<<Bot as Requester>::EditStory>();
    assert_multipart::<<Bot as Requester>::PostStory>();
    assert_multipart::<<Bot as Requester>::ReplaceStickerInSet>();
    assert_multipart::<<Bot as Requester>::SavePreparedInlineMessage>();
    assert_multipart::<<Bot as Requester>::SendAnimation>();
    assert_multipart::<<Bot as Requester>::SendAudio>();
    assert_multipart::<<Bot as Requester>::SendDocument>();
    assert_multipart::<<Bot as Requester>::SendLivePhoto>();
    assert_multipart::<<Bot as Requester>::SendMediaGroup>();
    assert_multipart::<<Bot as Requester>::SendPaidMedia>();
    assert_multipart::<<Bot as Requester>::SendPhoto>();
    assert_multipart::<<Bot as Requester>::SendPoll>();
    assert_multipart::<<Bot as Requester>::SendRichMessage>();
    assert_multipart::<<Bot as Requester>::SendSticker>();
    assert_multipart::<<Bot as Requester>::SendVideo>();
    assert_multipart::<<Bot as Requester>::SendVideoNote>();
    assert_multipart::<<Bot as Requester>::SendVoice>();
    assert_multipart::<<Bot as Requester>::SetBusinessAccountProfilePhoto>();
    assert_multipart::<<Bot as Requester>::SetChatPhoto>();
    assert_multipart::<<Bot as Requester>::SetMyProfilePhoto>();
    assert_multipart::<<Bot as Requester>::SetStickerSetThumbnail>();
    assert_multipart::<<Bot as Requester>::SetWebhook>();
    assert_multipart::<<Bot as Requester>::UploadStickerFile>();
}

/// Known mismatch pending the new codegen (audit B2-D01/B2R-01):
/// both ephemeral edits currently map to `JsonRequest`, so a new-file
/// upload serializes as a dangling `attach://` reference. This pin is
/// green today and must FAIL TO COMPILE once the generator maps them
/// to multipart — the signal to move them into the enumeration above.
#[test]
fn ephemeral_edits_currently_json_pending_codegen() {
    assert_json::<<Bot as Requester>::EditEphemeralMessageMedia>();
    assert_json::<<Bot as Requester>::EditEphemeralMessageText>();
}
