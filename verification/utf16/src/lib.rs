#[path = "get_or_default.rs"]
mod get_or_default;
#[path = "message_policy.rs"]
mod message_policy;
#[path = "update_policy.rs"]
mod update_policy;
#[path = "utf16_offset.rs"]
mod utf16_offset;
#[path = "wire_policy.rs"]
mod wire_policy;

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

    def input_content_shape (shapes : Slice Bool) : Std.U8 :=
      Teloxide.MessagePolicy.selectInputContentShape shapes.val

    def json_number_reconstruction
        (human_readable : Bool) (member_count : Std.Usize) : Bool :=
      Teloxide.MessagePolicy.shouldAttemptJsonNumberReconstruction
        human_readable member_count

    def discriminator_slot (buffer_len count : Std.Usize) : Option Std.Usize :=
      Teloxide.MessagePolicy.discriminatorSlot buffer_len count
    "#
}

lean_rust::lean! {
    #[lean(imports = ["Spec.UpdatePolicy"])]
    pub mod update_policy_spec;
    r#"
    open Aeneas Aeneas.Std

    def update_id_may_be_set (state : Std.U8) : Bool :=
      Teloxide.UpdatePolicy.updateIdMayBeSet state

    def observe_update_id (state : Std.U8) (value : Std.U32) : Std.U8 :=
      Teloxide.UpdatePolicy.observeUpdateId state value

    def update_id_value (state : Std.U8) (value : Std.U32) : Option Std.U32 :=
      Teloxide.UpdatePolicy.updateIdValue state value

    def stored_update_action
        (header_valid : Bool) (kind : Std.U8)
        (has_update has_update_id has_raw : Bool) : Std.U8 :=
      Teloxide.UpdatePolicy.storedUpdateAction header_valid kind
        has_update has_update_id has_raw

    def quarantine_ids_match (stored_id payload_id : Std.U32) : Bool :=
      Teloxide.UpdatePolicy.quarantineIdsMatch stored_id payload_id
    "#
}

#[lean_rust::model(
    refines = utf16_spec::byte_offset,
    requires = "Teloxide.Utf16.strictlyIncreasing",
    check = false
)]
pub fn model_byte_offset_in(boundaries: &[(usize, usize)], utf16: usize) -> Option<usize> {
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

lean_rust::lean! {
    #[lean(imports = ["Spec.GetOrDefault"])]
    pub mod get_or_default_spec;
    r#"
    open Aeneas Aeneas.Std

    /- The store/return policy lives in `Teloxide.GetOrDefault.freshPolicy`
       (Spec/GetOrDefault.lean). This wrapper DELEGATES to that canonical
       definition (α instantiated to the extracted u64 model type) instead
       of restating its body, so the refinement obligation below depends on
       the exact canonical spec: a change to the independent spec changes
       this wrapper and invalidates the refinement. -/
    def freshPolicy (fresh : Std.U64) : Std.U64 × Std.U64 :=
      Teloxide.GetOrDefault.freshPolicy (α := Std.U64) fresh
    "#
}

/// Pinned instance of the production store/return policy
/// (`get_or_default::fresh_policy`, generic in the dialogue type): both
/// result slots carry the same single default at the `u64` verification
/// instance. This pins the pair identity of the policy only; persistence
/// semantics for arbitrary production `D: Clone` (well-behaved `Clone`,
/// storage round-trip effects) are outside the proved domain.
#[lean_rust::model(
    refines = get_or_default_spec::fresh_policy
)]
pub fn model_fresh_policy_u64(default: u64) -> (u64, u64) {
    get_or_default::fresh_policy(default)
}

#[lean_rust::model(
    refines = nedobot_spec::actor_shape
)]
pub fn model_select_actor_shape(user_present: bool, chat_present: bool) -> u8 {
    match wire_policy::select_actor_shape(user_present, chat_present) {
        wire_policy::ActorShape::Missing => 0,
        wire_policy::ActorShape::User => 1,
        wire_policy::ActorShape::Chat => 2,
    }
}

#[lean_rust::model(
    refines = nedobot_spec::actor_wire_key
)]
pub fn model_actor_wire_key(is_poll: bool, is_chat: bool) -> u8 {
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

#[lean_rust::model(
    refines = message_policy_spec::input_content_shape
)]
pub fn model_select_input_content_shape(shapes: &[bool]) -> u8 {
    message_policy::select_input_content_shape(shapes)
}

#[lean_rust::model(
    refines = message_policy_spec::json_number_reconstruction
)]
pub fn model_json_number_reconstruction(human_readable: bool, member_count: usize) -> bool {
    message_policy::should_attempt_json_number_reconstruction(human_readable, member_count)
}

#[lean_rust::model(
    refines = message_policy_spec::discriminator_slot
)]
pub fn model_discriminator_slot(buffer_len: usize, count: usize) -> Option<usize> {
    message_policy::discriminator_slot(buffer_len, count)
}

// The verification crate encodes policy enums as small integers so the Lean
// specifications stay independent of the extracted Rust enum representation.
// The production functions below still receive and return the real enums.
fn update_id_state_from_code(code: u8, value: u32) -> update_policy::UpdateIdState {
    if code == 0 {
        update_policy::UpdateIdState::Missing
    } else if code == 1 {
        update_policy::UpdateIdState::Unique(value)
    } else {
        update_policy::UpdateIdState::Duplicate
    }
}

fn update_id_state_code(state: update_policy::UpdateIdState) -> u8 {
    match state {
        update_policy::UpdateIdState::Missing => 0,
        update_policy::UpdateIdState::Unique(_) => 1,
        update_policy::UpdateIdState::Duplicate => 2,
    }
}

fn stored_update_kind_from_code(code: u8) -> update_policy::StoredUpdateWireKind {
    if code == 0 {
        update_policy::StoredUpdateWireKind::Update
    } else if code == 1 {
        update_policy::StoredUpdateWireKind::Quarantined
    } else {
        update_policy::StoredUpdateWireKind::Other
    }
}

fn stored_update_action_code(action: update_policy::StoredUpdateAction) -> u8 {
    match action {
        update_policy::StoredUpdateAction::DecodeUpdate => 0,
        update_policy::StoredUpdateAction::DecodeQuarantined => 1,
        update_policy::StoredUpdateAction::Reject => 2,
    }
}

#[lean_rust::model(
    refines = update_policy_spec::update_id_may_be_set
)]
pub fn model_update_id_may_be_set(state: u8) -> bool {
    update_policy::update_id_may_be_set(update_id_state_from_code(state, 0))
}

#[lean_rust::model(
    refines = update_policy_spec::observe_update_id
)]
pub fn model_observe_update_id(state: u8, value: u32) -> u8 {
    update_id_state_code(update_policy::observe_update_id(
        update_id_state_from_code(state, value),
        value,
    ))
}

#[lean_rust::model(
    refines = update_policy_spec::update_id_value
)]
pub fn model_update_id_value(state: u8, value: u32) -> Option<u32> {
    update_policy::update_id_value(update_id_state_from_code(state, value))
}

#[lean_rust::model(
    refines = update_policy_spec::stored_update_action
)]
pub fn model_stored_update_action(
    header_valid: bool,
    kind: u8,
    has_update: bool,
    has_update_id: bool,
    has_raw: bool,
) -> u8 {
    stored_update_action_code(update_policy::stored_update_action(
        header_valid,
        stored_update_kind_from_code(kind),
        has_update,
        has_update_id,
        has_raw,
    ))
}

#[lean_rust::model(
    refines = update_policy_spec::quarantine_ids_match
)]
pub fn model_quarantine_ids_match(stored_id: u32, payload_id: u32) -> bool {
    update_policy::quarantine_ids_match(stored_id, payload_id)
}

#[path = "markdown_link_policy.rs"]
mod markdown_link_policy;

lean_rust::lean! {
    #[lean(imports = ["Spec.MarkdownLink"])]
    pub mod markdown_link_spec;
    r#"
    open Aeneas Aeneas.Std

    def link_url_escape (byte : Std.U8) : Bool :=
      Teloxide.MarkdownLink.linkUrlEscape byte
    "#
}

#[lean_rust::model(refines = markdown_link_spec::link_url_escape)]
pub fn model_link_url_escape(byte: u8) -> bool {
    markdown_link_policy::link_url_escape(byte)
}

#[path = "renderer_tag_order.rs"]
mod renderer_tag_order;

lean_rust::lean! {
    #[lean(imports = ["Spec.RendererTagOrder"])]
    pub mod renderer_tag_order_spec;
    r#"
    open Aeneas Aeneas.Std

    def shared_edge_precedes (left_extent right_extent left_index right_index : Usize)
        (closing : Bool) : Bool :=
      Teloxide.RendererTagOrder.sharedEdgePrecedes left_extent right_extent left_index right_index closing
    "#
}

#[lean_rust::model(refines = renderer_tag_order_spec::shared_edge_precedes)]
pub fn model_renderer_shared_edge_precedes(
    left_extent: usize,
    right_extent: usize,
    left_index: usize,
    right_index: usize,
    closing: bool,
) -> bool {
    matches!(
        renderer_tag_order::shared_edge_order(
            left_extent,
            right_extent,
            left_index,
            right_index,
            closing,
        ),
        std::cmp::Ordering::Less
    )
}

#[path = "parse_mode_policy.rs"]
mod parse_mode_policy;

lean_rust::lean! {
    pub mod parse_mode_policy_spec;
    r#"
    def should_apply_default (has_entities has_mode : Bool) : Bool :=
      match has_entities, has_mode with
      | false, false => true
      | _, _ => false
    "#
}

#[lean_rust::model(refines = parse_mode_policy_spec::should_apply_default)]
pub fn model_should_apply_default(has_entities: bool, has_mode: bool) -> bool {
    parse_mode_policy::should_apply_default(has_entities, has_mode)
}

#[path = "multipart_policy.rs"]
mod multipart_policy;

lean_rust::lean! {
    #[lean(imports = ["Aeneas"])]
    pub mod multipart_policy_spec;
    r#"
    open Aeneas Aeneas.Std

    -- The canonical JSON encoding of an object with no members is exactly the
    -- two braces, with neither whitespace nor any preceding or following bytes.
    def empty_object_bytes : Array U8 2#usize :=
      Array.make 2#usize [123#u8, 125#u8]
    "#
}

#[lean_rust::model(refines = multipart_policy_spec::empty_object_bytes)]
pub fn model_empty_json_object() -> [u8; 2] {
    *multipart_policy::EMPTY_JSON_OBJECT
}

lean_rust::lean! {
    #[lean(imports = ["Spec.MultipartOccurrence"])]
    pub mod multipart_occurrence_spec;
    r#"
    def keep_attachment_name (hasCapacity seen : Bool) : Bool :=
      Teloxide.MultipartOccurrence.keeps hasCapacity seen
    "#
}

/// Policy at the actual canonical attachment-name table in multipart encoding.
#[lean_rust::model(refines = multipart_occurrence_spec::keep_attachment_name)]
pub fn model_keep_attachment_name(has_capacity: bool, already_seen: bool) -> bool {
    multipart_policy::keep_attachment_name(has_capacity, already_seen)
}

#[path = "ephemeral_address_policy.rs"]
mod ephemeral_address_policy;

lean_rust::lean! {
    #[lean(imports = ["Spec.EphemeralAddress"])]
    pub mod ephemeral_address_spec;
    r#"
    open Aeneas Aeneas.Std

    def address_code (address : Option (Bool × Bool)) : Std.U8 :=
      Teloxide.EphemeralAddress.code address
    "#
}

#[lean_rust::model(refines = ephemeral_address_spec::address_code)]
pub fn model_ephemeral_address(address: Option<(bool, bool)>) -> u8 {
    use ephemeral_address_policy::EphemeralSendMode;
    match EphemeralSendMode::from_address(address) {
        EphemeralSendMode::Chat => 0,
        EphemeralSendMode::EmptyParameters => 1,
        EphemeralSendMode::CallbackReply => 2,
        EphemeralSendMode::Receiver => 3,
    }
}

#[path = "sqlite_path_policy.rs"]
mod sqlite_path_policy;

lean_rust::lean! {
    #[lean(imports = ["Aeneas"])]
    pub mod sqlite_path_spec;
    r#"
    open Aeneas Aeneas.Std

    def classify (path : Slice U8) : U8 :=
      if path.val = [58#u8, 109#u8, 101#u8, 109#u8, 111#u8, 114#u8, 121#u8, 58#u8]
      then 0#u8
      else if path.val.take 5 = [102#u8, 105#u8, 108#u8, 101#u8, 58#u8]
      then 1#u8
      else 2#u8
    "#
}

#[lean_rust::model(refines = sqlite_path_spec::classify)]
pub fn model_sqlite_path(path: &[u8]) -> u8 {
    use sqlite_path_policy::SqlitePathKind;
    match sqlite_path_policy::classify_sqlite_path(path) {
        SqlitePathKind::Memory => 0,
        SqlitePathKind::FilePrefix => 1,
        SqlitePathKind::Literal => 2,
    }
}

#[path = "message_link_policy.rs"]
mod message_link_policy;

lean_rust::lean! {
    #[lean(imports = ["Aeneas"])]
    pub mod message_link_spec;
    r#"
    open Aeneas Aeneas.Std

    def ordinary (id : I32) (ephemeral receiver : Bool) : Bool :=
      match ephemeral, receiver with
      | false, false => decide (0#i32 < id)
      | _, _ => false
    "#
}

#[lean_rust::model(refines = message_link_spec::ordinary)]
pub fn model_message_link(id: i32, ephemeral: bool, receiver: bool) -> bool {
    message_link_policy::ordinary_link_markers(ephemeral, receiver)
        && message_link_policy::positive_link_id(id)
}

#[path = "pre_fence.rs"]
mod pre_fence;

lean_rust::lean! {
    #[lean(imports = ["Aeneas"])]
    pub mod pre_fence_spec;
    r#"
    open Aeneas Aeneas.Std

    -- The MarkdownV2 closing fence has three graves and no line terminator.
    def close_token : Array U8 3#usize :=
      Array.make 3#usize [96#u8, 96#u8, 96#u8]
    "#
}

#[lean_rust::model(refines = pre_fence_spec::close_token)]
pub fn model_pre_close() -> [u8; 3] {
    pre_fence::pre_close_bytes()
}

#[path = "custom_emoji_policy.rs"]
mod custom_emoji_policy;

lean_rust::lean! {
    #[lean(imports = ["Aeneas"])]
    pub mod custom_emoji_spec;
    r#"
    open Aeneas Aeneas.Std

    -- The MarkdownV2 custom emoji opener is exclamation mark followed by left bracket.
    def open_token : Array U8 2#usize :=
      Array.make 2#usize [33#u8, 91#u8]
    "#
}

#[lean_rust::model(refines = custom_emoji_spec::open_token)]
pub fn model_custom_emoji_open() -> [u8; 2] {
    *custom_emoji_policy::CUSTOM_EMOJI_OPEN_BYTES
}
#[path = "markdown_separator_policy.rs"]
mod markdown_separator_policy;

lean_rust::lean! {
    #[lean(imports = ["Spec.MarkdownSeparator"])]
    pub mod markdown_separator_spec;
    r#"
    open Aeneas Aeneas.Std

    def italic_needs_separator (input : Slice U8) : Bool :=
      Teloxide.MarkdownSeparator.italicNeedsSeparator input.val

    def underline_needs_separator (input : Slice U8) : Bool :=
      Teloxide.MarkdownSeparator.underlineNeedsSeparator input.val
    "#
}

#[lean_rust::model(refines = markdown_separator_spec::italic_needs_separator)]
pub fn model_markdown_italic_needs_separator(input: &[u8]) -> bool {
    markdown_separator_policy::italic_needs_separator(input)
}

#[lean_rust::model(refines = markdown_separator_spec::underline_needs_separator)]
pub fn model_markdown_underline_needs_separator(input: &[u8]) -> bool {
    markdown_separator_policy::underline_needs_separator(input)
}

#[path = "command_name.rs"]
mod command_name;

lean_rust::lean! {
    #[lean(imports = ["Aeneas"])]
    pub mod command_name_spec;
    r#"
    open Aeneas Aeneas.Std

    -- Registration keeps the renamed command name and ignores the parser
    -- prefix, which only affects incoming updates and help output.
    def registration_name (_pfx : Str) (nm : String) : String := nm
    "#
}

#[lean_rust::model(refines = command_name_spec::registration_name)]
pub fn model_registration_name(pfx: &str, nm: String) -> String {
    command_name::registration_name(pfx, nm)
}

#[path = "star_offset.rs"]
mod star_offset;

lean_rust::lean! {
    #[lean(imports = ["Aeneas"])]
    pub mod star_offset_spec;
    r#"
    open Aeneas Aeneas.Std

    def advance (offset : U32) (pageLen : Usize) : Option U32 :=
      let total := offset.val + pageLen.val
      if bounded : total < 2 ^ 32 then
        some (U32.ofNatCore total bounded)
      else
        none
    "#
}

#[lean_rust::model(refines = star_offset_spec::advance)]
pub fn model_star_offset(offset: u32, page_len: usize) -> Option<u32> {
    star_offset::advance_star_transaction_offset(offset, page_len)
}

#[path = "chat_permissions_inheritance.rs"]
mod chat_permissions_inheritance;

lean_rust::lean! {
    pub mod chat_permissions_spec;
    r#"
    def effective (pin send : Bool) (topics reactions editTag : Option Bool) :
        Bool × Bool × Bool :=
      (topics.getD pin, reactions.getD send, editTag.getD pin)
    "#
}

#[lean_rust::model(refines = chat_permissions_spec::effective)]
pub fn model_chat_permissions(
    pin: bool,
    send: bool,
    topics: Option<bool>,
    reactions: Option<bool>,
    edit_tag: Option<bool>,
) -> (bool, (bool, bool)) {
    let (topics, reactions, edit_tag) =
        chat_permissions_inheritance::inherit_permissions(pin, send, topics, reactions, edit_tag);
    (topics, (reactions, edit_tag))
}

#[path = "help_username.rs"]
mod help_username;

lean_rust::lean! {
    #[lean(imports = ["Aeneas"])]
    pub mod help_username_spec;
    r#"
    open Aeneas Aeneas.Std

    -- The username from get_me replaces any previous help suffix; None clears it.
    def replace (_previous from_me : Option String) : Option String := from_me
    "#
}

#[lean_rust::model(refines = help_username_spec::replace)]
pub fn model_replace_help_username(
    previous: Option<String>,
    from_me: Option<String>,
) -> Option<String> {
    help_username::replace_help_username(previous, from_me)
}

#[path = "polling_subscription.rs"]
mod polling_subscription;

lean_rust::lean! {
    #[lean(imports = ["Aeneas", "Spec.PollingSubscription"])]
    pub mod polling_subscription_spec;
    r#"
    open Aeneas Aeneas.Std

    def after_response (pending : Option U64) (succeeded stopping : Bool) : Option U64 :=
      Teloxide.PollingSubscription.afterResponse pending succeeded stopping

    def after_drop_attempt (consumed initial_drop explicitly_rejected : Bool) : Bool :=
      Teloxide.PollingSubscription.afterDropAttempt consumed initial_drop explicitly_rejected
    "#
}

#[lean_rust::model(refines = polling_subscription_spec::after_response)]
pub fn model_polling_subscription(
    pending: Option<u64>,
    succeeded: bool,
    stopping: bool,
) -> Option<u64> {
    polling_subscription::after_response(pending, succeeded, stopping)
}

#[lean_rust::model(refines = polling_subscription_spec::after_drop_attempt)]
pub fn model_polling_drop_attempt(
    consumed: bool,
    initial_drop: bool,
    explicitly_rejected: bool,
) -> bool {
    polling_subscription::after_drop_attempt(consumed, initial_drop, explicitly_rejected)
}

mod renderer_literal_policy;

lean_rust::lean! {
    #[lean(imports = ["Aeneas"])]
    pub mod renderer_literal_policy_spec;
    r#"
    open Aeneas Aeneas.Std

    def markdown_reserved (scalar : Std.U32) : Bool :=
      ([92#u32, 95#u32, 42#u32, 91#u32, 93#u32, 40#u32, 41#u32, 126#u32, 96#u32,
        62#u32, 35#u32, 43#u32, 45#u32, 61#u32, 124#u32, 123#u32, 125#u32, 46#u32,
        33#u32] : List Std.U32).contains scalar

    def html_escape_kind (scalar : Std.U32) : Std.U8 :=
      if scalar = 38#u32 then 38#u8
      else if scalar = 60#u32 then 60#u8
      else if scalar = 62#u32 then 62#u8
      else 0#u8
    "#
}

#[lean_rust::model(refines = renderer_literal_policy_spec::markdown_reserved)]
pub fn model_renderer_markdown_reserved(scalar: u32) -> bool {
    renderer_literal_policy::markdown_reserved(scalar)
}

#[lean_rust::model(refines = renderer_literal_policy_spec::html_escape_kind)]
pub fn model_renderer_html_escape_kind(scalar: u32) -> u8 {
    renderer_literal_policy::html_escape_kind(scalar)
}

#[path = "percentage_policy.rs"]
mod percentage_policy;

lean_rust::lean! {
    #[lean(imports = ["Aeneas"])]
    pub mod percentage_spec;
    r#"
    open Aeneas Aeneas.Std

    -- A percentage is exactly a byte in 0..=100; all other bytes are rejected.
    def checked_value (value : U8) : Option U8 :=
      if value ≤ 100#u8 then some value else none
    "#
}

#[lean_rust::model(refines = percentage_spec::checked_value)]
pub fn model_percentage_checked_value(value: u8) -> Option<u8> {
    percentage_policy::checked_value(value)
}

#[path = "inaccessible_message_policy.rs"]
mod inaccessible_message_policy;

lean_rust::lean! {
    #[lean(imports = ["Aeneas"])]
    pub mod inaccessible_message_spec;
    r#"
    open Aeneas Aeneas.Std

    -- Telegram marks a deleted or otherwise inaccessible message with date 0.
    def is_inaccessible (timestamp : I64) : Bool := timestamp = 0#i64
    "#
}

#[lean_rust::model(refines = inaccessible_message_spec::is_inaccessible)]
pub fn model_inaccessible_message(timestamp: i64) -> bool {
    inaccessible_message_policy::is_inaccessible(timestamp)
}

#[path = "cache_policy.rs"]
mod cache_policy;

lean_rust::lean! {
    #[lean(imports = ["Spec.CacheInvalidation"])]
    pub mod cache_invalidation_spec;
    r#"
    open Aeneas Aeneas.Std

    def valid_disposition (disposition : Std.U8) : Prop :=
      Teloxide.CacheInvalidation.validDisposition disposition

    def invalidates (disposition : Std.U8) : Bool :=
      Teloxide.CacheInvalidation.invalidates disposition

    def drop_disposition (started resolved : Bool) : Std.U8 :=
      Teloxide.CacheInvalidation.dropDisposition started resolved
    "#
}

#[lean_rust::model(
    refines = cache_invalidation_spec::invalidates,
    requires = "Teloxide.CacheInvalidation.validDisposition"
)]
pub fn model_invalidates_cache(disposition: u8) -> bool {
    let md = if disposition == 0 {
        cache_policy::MutationDisposition::Applied
    } else if disposition == 1 {
        cache_policy::MutationDisposition::NotApplied
    } else {
        cache_policy::MutationDisposition::Indeterminate
    };
    cache_policy::invalidates_cache(md)
}

#[lean_rust::model(
    refines = cache_invalidation_spec::drop_disposition
)]
pub fn model_drop_disposition(started: bool, resolved: bool) -> u8 {
    match cache_policy::drop_disposition(started, resolved) {
        cache_policy::MutationDisposition::Applied => 0,
        cache_policy::MutationDisposition::NotApplied => 1,
        cache_policy::MutationDisposition::Indeterminate => 2,
    }
}

#[path = "inmem_lease_policy.rs"]
mod inmem_lease_policy;

lean_rust::lean! {
    #[lean(imports = ["Aeneas"])]
    pub mod inmem_lease_spec;
    r#"
    -- Admission matrix: only a bare Wasm target lacks the std clock.
    def admits : Bool → Bool → Bool
      | true, true => false
      | _, _ => true
    "#
}

#[lean_rust::model(refines = inmem_lease_spec::admits)]
pub fn model_inmem_lease_admission(wasm_family: bool, unknown_os: bool) -> bool {
    inmem_lease_policy::admits_leases(wasm_family, unknown_os)
}

#[path = "dispatcher_worker_owner.rs"]
mod dispatcher_worker_owner;

lean_rust::lean! {
    #[lean(imports = ["Aeneas", "Spec.DispatcherWorker"])]
    pub mod dispatcher_worker_spec;
    r#"
    open Aeneas Aeneas.Std

    def releaseWorker (owned : Option U64) (joined : Bool) : Option U64 × Option U64 :=
      Teloxide.DispatcherWorker.release owned joined
    "#
}

#[lean_rust::model(refines = dispatcher_worker_spec::release_worker)]
pub fn model_dispatcher_worker_release(
    owned: Option<u64>,
    joined: bool,
) -> (Option<u64>, Option<u64>) {
    let mut slot = owned;
    let end = if joined {
        dispatcher_worker_owner::WorkerEnd::Joined
    } else {
        dispatcher_worker_owner::WorkerEnd::Abandoned
    };
    let grant = dispatcher_worker_owner::release_worker(&mut slot, end);
    (slot, grant)
}

#[path = "cloudflare_sqlite_cas_policy.rs"]
mod cloudflare_sqlite_cas_policy;

lean_rust::lean! {
    #[lean(imports = ["Aeneas", "Spec.DurableObjectCas"])]
    pub mod durable_object_cas_spec;
    r#"
    open Aeneas Aeneas.Std

    def admitted_revision
        (same_handle same_scope same_key : Bool) (revision : I64) : Option I64 :=
      if (Teloxide.DurableObjectCas.admit same_handle same_scope same_key revision.val).isSome
      then some revision
      else none
    "#
}

#[lean_rust::model(refines = durable_object_cas_spec::admitted_revision)]
pub fn model_durable_object_admitted_revision(
    same_handle: bool,
    same_scope: bool,
    same_key: bool,
    revision: i64,
) -> Option<i64> {
    cloudflare_sqlite_cas_policy::admitted_revision(same_handle, same_scope, same_key, revision)
}

#[path = "outbound_scheduler_policy.rs"]
mod outbound_scheduler_policy;

lean_rust::lean! {
    #[lean(imports = ["Aeneas", "Spec.OutboundScheduler"])]
    pub mod outbound_scheduler_spec;
    r#"
    open Aeneas Aeneas.Std

    def shiftedSequence (sequence minimum : U64) : Option U64 :=
      if h : sequence.val - minimum.val < 2 ^ 64 then
        if minimum.val ≤ sequence.val then
          some (U64.ofNatCore (sequence.val - minimum.val) h)
        else none
      else none

    def retireLane (pendingEmpty : Bool) (activePermits : Usize) : Bool :=
      Teloxide.OutboundScheduler.laneRetirable pendingEmpty activePermits.val

    def retireWindow (remainingDebits : Usize) : Bool :=
      Teloxide.OutboundScheduler.windowRetirable remainingDebits.val
    "#
}

#[lean_rust::model(refines = outbound_scheduler_spec::shifted_sequence)]
pub fn model_outbound_shifted_sequence(sequence: u64, minimum: u64) -> Option<u64> {
    outbound_scheduler_policy::shifted_sequence(sequence, minimum)
}

#[lean_rust::model(refines = outbound_scheduler_spec::retire_lane)]
pub fn model_outbound_retire_lane(pending_empty: bool, active_permits: usize) -> bool {
    outbound_scheduler_policy::retire_lane(pending_empty, active_permits)
}

#[lean_rust::model(refines = outbound_scheduler_spec::retire_window)]
pub fn model_outbound_retire_window(remaining_debits: usize) -> bool {
    outbound_scheduler_policy::retire_window(remaining_debits)
}

#[path = "drafter_preview_address_policy.rs"]
mod drafter_preview_address_policy;

lean_rust::lean! {
    #[lean(imports = ["Aeneas", "Spec.DrafterPreviewAddress"])]
    pub mod drafter_preview_address_spec;
    r#"
    open Aeneas Aeneas.Std

    def routeCode (business modern receiver callback : Bool) : U8 :=
      match Teloxide.DrafterPreviewAddress.route business [modern, receiver, callback] with
      | .ordinary => 0#u8
      | .business => 1#u8
      | .ephemeral => 2#u8
    "#
}

#[lean_rust::model(refines = drafter_preview_address_spec::route_code)]
pub fn model_drafter_preview_address(
    business: bool,
    modern: bool,
    receiver: bool,
    callback: bool,
) -> u8 {
    use drafter_preview_address_policy::{classify_preview_address, PreviewAddress};
    match classify_preview_address(business, modern, receiver, callback) {
        PreviewAddress::Ordinary => 0,
        PreviewAddress::Business => 1,
        PreviewAddress::Ephemeral => 2,
    }
}

#[path = "command_route_policy.rs"]
mod command_route_policy;

lean_rust::lean! {
    #[lean(imports = ["Aeneas", "Spec.CommandRoute"])]
    pub mod command_route_spec;
    r#"
    open Aeneas Aeneas.Std
    open Teloxide.CommandRoute

    def step
        (legacy : Option (Bool × (U64 × U64)))
        (counted : Option (Option (U64 × U64)))
        (hit : Option (U64 × U64)) : U8 × Option (U64 × U64) :=
      let state := match legacy, counted with
        | some (true, value), _ => Decision.legacy value
        | some (false, err), _ => Decision.legacyError err
        | none, none => Decision.unknown
        | none, some (some value) => Decision.unique value
        | none, some none => Decision.ambiguous
      match advance state hit with
      | .unknown => (0#u8, none)
      | .unique value => (1#u8, some value)
      | .ambiguous => (2#u8, none)
      | .legacy value => (3#u8, some value)
      | .legacyError err => (4#u8, some err)
    "#
}

/// Opaque route and argument/error identities stay independently observable.
#[lean_rust::model(refines = command_route_spec::step)]
pub fn model_command_route_step(
    legacy: Option<(bool, (u64, u64))>,
    counted: Option<Option<(u64, u64)>>,
    hit: Option<(u64, u64)>,
) -> (u8, Option<(u64, u64)>) {
    use command_route_policy::{command_route_step, CommandRoute};
    let state = match legacy {
        Some((true, value)) => CommandRoute::Legacy(value),
        Some((false, err)) => CommandRoute::LegacyError(err),
        None => match counted {
            None => CommandRoute::Unknown,
            Some(Some(value)) => CommandRoute::Unique(value),
            Some(None) => CommandRoute::Ambiguous,
        },
    };
    match command_route_step(state, hit) {
        CommandRoute::Unknown => (0, None),
        CommandRoute::Unique(value) => (1, Some(value)),
        CommandRoute::Ambiguous => (2, None),
        CommandRoute::Legacy(value) => (3, Some(value)),
        CommandRoute::LegacyError(err) => (4, Some(err)),
    }
}

#[path = "game_score_policy.rs"]
mod game_score_policy;

lean_rust::lean! {
    #[lean(imports = ["Aeneas"])]
    pub mod game_score_spec;
    r#"
    open Aeneas Aeneas.Std

    -- The sign rule refers to the mathematical integer, independent of
    -- the production comparison on a Rust i32.
    def admissible (score : I32) : Bool := decide ((0 : Int) ≤ score.val)
    "#
}

/// Pure sign-admission policy shared by normal and inline game requests.
/// The integration tests cover the separate HTTP dispatch boundary.
#[lean_rust::model(refines = game_score_spec::admissible)]
pub fn model_game_score_admission(score: i32) -> bool {
    game_score_policy::admissible_game_score(score)
}

#[path = "outbox_heartbeat_policy.rs"]
mod outbox_heartbeat_policy;

lean_rust::lean! {
    #[lean(imports = ["Aeneas", "Spec.OutboxHeartbeat"])]
    pub mod outbox_heartbeat_spec;
    r#"
    open Aeneas Aeneas.Std

    def admit (candidate : Option U64) (roundingFits : Bool) : Option U64 :=
      Teloxide.OutboxHeartbeat.admit candidate roundingFits
    "#
}

/// The u64 is an opaque identifier for the exact deadline, not a clock model.
#[lean_rust::model(refines = outbox_heartbeat_spec::admit)]
pub fn model_outbox_heartbeat(candidate: Option<u64>, rounding_fits: bool) -> Option<u64> {
    outbox_heartbeat_policy::admit_timer_deadline(candidate, rounding_fits)
}

#[path = "drafter_timer_deadline_policy.rs"]
mod drafter_timer_deadline_policy;

lean_rust::lean! {
    #[lean(imports = ["Aeneas", "Spec.DrafterTimerDeadline"])]
    pub mod drafter_timer_deadline_spec;
    r#"
    open Aeneas Aeneas.Std

    def choose (candidate : Option U64) (roundingFits : Bool) (enclosing : U64) :
        Option U64 × U64 :=
      Teloxide.DrafterTimerDeadline.choose candidate roundingFits enclosing
    "#
}

/// The u64 is an opaque deadline identity, not a platform clock model.
#[lean_rust::model(refines = drafter_timer_deadline_spec::choose)]
pub fn model_drafter_timer_deadline(
    candidate: Option<u64>,
    rounding_fits: bool,
    enclosing: u64,
) -> (Option<u64>, u64) {
    use drafter_timer_deadline_policy::{admit_deadline, enclosed_deadline};
    let admitted = admit_deadline(candidate, rounding_fits);
    (admitted, enclosed_deadline(admitted, enclosing))
}

#[path = "url_prefix_policy.rs"]
mod url_prefix_policy;

lean_rust::lean! {
    #[lean(imports = ["Aeneas"])]
    pub mod url_prefix_spec;
    r#"
    open Aeneas Aeneas.Std

    -- Offsets refer to the first actual colon and first body delimiter.
    -- An absent body delimiter uses the Rust adapter's sentinel.
    def admits (colon firstDelimiter : Usize) : Bool :=
      decide (0 < colon.val ∧ colon.val < firstDelimiter.val)
    "#
}

/// Boundary admission for the first colon of an unparsed URL.
#[lean_rust::model(refines = url_prefix_spec::admits)]
pub fn model_url_leading_scheme_colon(colon: usize, first_delimiter: usize) -> bool {
    url_prefix_policy::leading_scheme_colon(colon, first_delimiter)
}

#[path = "server_failure_policy.rs"]
mod server_failure_policy;

lean_rust::lean! {
    #[lean(imports = ["Aeneas"])]
    pub mod server_failure_spec;
    r#"
    open Aeneas Aeneas.Std

    -- The status class is the hundreds digit, and HTTP has precedence.
    def authoritativeStatus (http envelope : U16) : U16 :=
      if http.val / 100 = 5 then http
      else if envelope.val / 100 = 5 then envelope
      else 0#u16
    "#
}

/// Pure priority between two independent server failure observations.
#[lean_rust::model(refines = server_failure_spec::authoritative_status)]
pub fn model_server_failure_code(http: u16, envelope: u16) -> u16 {
    server_failure_policy::server_failure_code(http, envelope)
}

#[path = "version_admission_policy.rs"]
mod version_admission_policy;

lean_rust::lean! {
    #[lean(imports = ["Spec.StorageVersionAdmission"])]
    pub mod storage_version_admission_spec;
    r#"
    def admits (instanceMatches keyMatches provisional ownerMatches commitAcknowledged : Bool) : Bool :=
      Teloxide.StorageVersionAdmission.admits instanceMatches keyMatches provisional
        ownerMatches commitAcknowledged
    "#
}

/// Scope and transaction authority for an observed version admitted to CAS.
#[lean_rust::model(refines = storage_version_admission_spec::admits)]
pub fn model_storage_version_admission(
    instance_matches: bool,
    key_matches: bool,
    provisional: bool,
    owner_matches: bool,
    commit_acknowledged: bool,
) -> bool {
    version_admission_policy::admit_version(
        instance_matches,
        key_matches,
        provisional,
        owner_matches,
        commit_acknowledged,
    )
}
