//! These Bot request types support multipart file attachments.

use teloxide_core::{
    requests::{MultipartRequest, Requester},
    Bot,
};

trait AssertMultipartRequest {}
impl<P> AssertMultipartRequest for MultipartRequest<P> {}

fn assert_multipart<T: AssertMultipartRequest>() {}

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
