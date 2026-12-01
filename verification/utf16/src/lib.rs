#[path = "utf16_offset.rs"]
mod utf16_offset;
#[path = "wire_policy.rs"]
mod wire_policy;
#[path = "message_policy.rs"]
mod message_policy;

lean_rust::lean! {
    #[lean(imports = ["Spec.AeneasLookup"])]
    pub mod utf16_spec;
    r#"
    open Aeneas Aeneas.Std

    def byte_offset
        (boundaries : Slice (Std.Usize × Std.Usize)) (utf16 : Std.Usize) :
        Option Std.Usize :=
      Teloxide.Utf16.byteOffset boundaries utf16

    def byte_range
        (boundaries : Slice (Std.Usize × Std.Usize))
        (offset length : Std.Usize) : Option (Std.Usize × Std.Usize) :=
      Teloxide.Utf16.byteRange boundaries offset length
    "#
}

lean_rust::lean! {
    #[lean(imports = ["Spec.NedoBotUnblock"])]
    pub mod nedobot_spec;
    r#"
    open Aeneas Aeneas.Std

    def actor_shape (user_present chat_present : Bool) : U8 :=
      Handoff.NedoBotUnblock.actorShapeCode user_present chat_present

    def actor_wire_key (is_poll is_chat : Bool) : U8 :=
      Handoff.NedoBotUnblock.actorWireKeyCode is_poll is_chat
    "#
}

lean_rust::lean! {
    #[lean(imports = ["Spec.MessagePolicy"])]
    pub mod message_policy_spec;
    r#"
    open Aeneas Aeneas.Std

    def classify_discriminators (discriminators : Slice Std.U8) : Std.U8 :=
      Teloxide.MessagePolicy.classifyDiscriminators discriminators.val

    def field_is_owned (selected field : Std.U8) : Bool :=
      Teloxide.MessagePolicy.fieldIsOwned selected field
    "#
}

#[lean_rust::model(
    refines = utf16_spec::byte_offset,
    requires = "Teloxide.Utf16.strictlyIncreasing",
    check = false
)]
pub fn model_byte_offset_in(
    boundaries: &[(usize, usize)],
    utf16: usize,
) -> Option<usize> {
    utf16_offset::byte_offset_in(boundaries, utf16)
}

#[lean_rust::model(
    refines = utf16_spec::byte_range,
    requires = "Teloxide.Utf16.strictlyIncreasingRange",
    check = false
)]
pub fn model_byte_range_in(
    boundaries: &[(usize, usize)],
    offset: usize,
    length: usize,
) -> Option<(usize, usize)> {
    utf16_offset::byte_range_in(boundaries, offset, length)
}

#[lean_rust::model(
    refines = nedobot_spec::actor_shape
)]
pub fn model_select_actor_shape(
    user_present: bool,
    chat_present: bool,
) -> u8 {
    match wire_policy::select_actor_shape(user_present, chat_present) {
        wire_policy::ActorShape::Missing => 0,
        wire_policy::ActorShape::User => 1,
        wire_policy::ActorShape::Chat => 2,
    }
}

#[lean_rust::model(
    refines = nedobot_spec::actor_wire_key
)]
pub fn model_actor_wire_key(
    is_poll: bool,
    is_chat: bool,
) -> u8 {
    let context = if is_poll {
        wire_policy::ActorContext::Poll
    } else {
        wire_policy::ActorContext::Reaction
    };
    match wire_policy::actor_wire_key(context, is_chat) {
        wire_policy::ActorWireKey::User => 0,
        wire_policy::ActorWireKey::VoterChat => 1,
        wire_policy::ActorWireKey::ActorChat => 2,
    }
}

#[lean_rust::model(
    refines = message_policy_spec::classify_discriminators
)]
pub fn model_classify_message_discriminators(discriminators: &[u8]) -> u8 {
    message_policy::classify_discriminators(discriminators)
}

#[lean_rust::model(
    refines = message_policy_spec::field_is_owned
)]
pub fn model_message_field_is_owned(selected: u8, field: u8) -> bool {
    message_policy::field_is_owned(selected, field)
}
