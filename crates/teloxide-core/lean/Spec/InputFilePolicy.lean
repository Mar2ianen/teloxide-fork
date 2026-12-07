/-!
Independent specification for attachment routing at the multipart boundary.
A local source has no reusable Telegram wire reference, so it requires its
own form part; a reusable file ID or URL already provides the wire reference.
The five-code representation is for the verification adapter only, not wire.
-/
namespace Teloxide.InputFilePolicy

inductive Source where
  | reader | filesystemPath | inMemory | url | fileId
  deriving DecidableEq

def reusableReference (source : Source) : Prop :=
  source = .fileId ∨ source = .url

def needsAttachment (source : Source) : Bool :=
  if source = .fileId ∨ source = .url then false else true

def sourceCode (code : Nat) : Option Source :=
  ([.reader, .filesystemPath, .inMemory, .url, .fileId] : List Source)[code]?

def needsAttachmentCode (code : Nat) : Option Bool :=
  (sourceCode code).map needsAttachment

theorem attachment_iff_no_reusable_reference (source : Source) :
    needsAttachment source = true ↔ ¬ reusableReference source := by
  cases source <;> simp [needsAttachment, reusableReference]

theorem readers_paths_buffers_require_upload :
    (needsAttachmentCode 0, needsAttachmentCode 1, needsAttachmentCode 2) =
      (some true, some true, some true) := by rfl

theorem remote_references_need_no_upload :
    (needsAttachmentCode 3, needsAttachmentCode 4) = (some false, some false) := by rfl

end Teloxide.InputFilePolicy
