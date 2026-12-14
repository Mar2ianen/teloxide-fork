//! Shared sanction executor: prepare-all → start → Telegram effect →
//! finish, per target. Detector/policy decisions happen before this
//! crate; rendering of outcomes stays with the transport adapter.
//!
//! Scope: applying user restrictions (mute/ban/auto_mute), recording
//! warnings, revoking restrictions, and deciding and executing undo.
//! Sender-chat operations are outside the executor's scope.
//!
//! This crate has no teloxide/sqlx dependencies: durable storage and
//! Telegram effects are injected through ports (`ModerationStore`,
//! `TelegramEffectPort`) implemented by the host application.

use async_trait::async_trait;
use chrono::{DateTime, Utc};

/// Typed errors crossing the crate boundary. Store implementations map
/// their backend errors onto `Store` (message only; no backend types
/// leak into the contract). `InvalidInput` is a caller contract breach
/// detected before any effect.
#[derive(Debug)]
pub enum Error {
    Store(String),
    InvalidInput(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Store(message) => write!(f, "moderation store error: {message}"),
            Error::InvalidInput(message) => write!(f, "invalid moderation input: {message}"),
        }
    }
}

impl std::error::Error for Error {}

/// Typed sanction target. User and sender-chat identities are distinct
/// even when numeric ids could collide in a host buffer: hosts must not
/// silently convert between variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TargetRef {
    User(i64),
    SenderChat(i64),
}

impl TargetRef {
    /// Telegram user ids are positive; channel ids are negative.
    pub fn user(user_id: i64) -> Result<Self, Error> {
        if user_id <= 0 {
            return Err(Error::InvalidInput("user target id must be positive".to_string()));
        }
        Ok(Self::User(user_id))
    }

    pub fn sender_chat(chat_id: i64) -> Result<Self, Error> {
        if chat_id >= 0 {
            return Err(Error::InvalidInput("sender chat id must be negative".to_string()));
        }
        Ok(Self::SenderChat(chat_id))
    }

    pub fn user_id(self) -> Option<i64> {
        match self {
            TargetRef::User(user_id) => Some(user_id),
            TargetRef::SenderChat(_) => None,
        }
    }

    pub fn sender_chat_id(self) -> Option<i64> {
        match self {
            TargetRef::User(_) => None,
            TargetRef::SenderChat(chat_id) => Some(chat_id),
        }
    }

    pub fn is_user(self) -> bool {
        matches!(self, TargetRef::User(_))
    }

    pub fn is_sender_chat(self) -> bool {
        matches!(self, TargetRef::SenderChat(_))
    }
}

/// How the numeric target was selected. Only `Username` carries a live
/// ownership obligation before any Telegram effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetResolutionSource {
    Username,
    UserId,
    Reply,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BatchTarget {
    pub user_id: i64,
    pub resolution_source: TargetResolutionSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_username: Option<String>,
}

impl BatchTarget {
    pub fn reply(user_id: i64) -> Self {
        Self { user_id, resolution_source: TargetResolutionSource::Reply, requested_username: None }
    }

    pub fn numeric(user_id: i64) -> Self {
        Self {
            user_id,
            resolution_source: TargetResolutionSource::UserId,
            requested_username: None,
        }
    }

    pub fn username(user_id: i64, requested_username: String) -> Self {
        Self {
            user_id,
            resolution_source: TargetResolutionSource::Username,
            requested_username: Some(requested_username),
        }
    }

    /// Returns the normalized username only for targets whose command text was
    /// an `@username`; the recipient must re-confirm it against the live API.
    pub fn requested_username(&self) -> Option<&str> {
        (self.resolution_source == TargetResolutionSource::Username)
            .then_some(self.requested_username.as_deref())
            .flatten()
    }

    pub fn target_ref(&self) -> TargetRef {
        TargetRef::User(self.user_id)
    }
}

/// Typed sanction kind. Serializes to the exact strings stored in
/// `manual_moderation_actions.action` since the first migration; those
/// strings are the compatibility contract this enum pins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SanctionKind {
    Mute,
    Ban,
    Warn,
    AutoMute,
}

impl SanctionKind {
    pub const ALL: [Self; 4] = [Self::Mute, Self::Ban, Self::Warn, Self::AutoMute];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mute => "mute",
            Self::Ban => "ban",
            Self::Warn => "warn",
            Self::AutoMute => "auto_mute",
        }
    }

    pub fn from_db_str(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == value)
    }
}

/// Lifecycle status of one sanction action row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ActionStatus {
    Pending,
    Processing,
    Applied,
    Failed,
    Unknown,
    Revoked,
    Superseded,
    Expired,
}

impl ActionStatus {
    pub const ALL: [Self; 8] = [
        Self::Pending,
        Self::Processing,
        Self::Applied,
        Self::Failed,
        Self::Unknown,
        Self::Revoked,
        Self::Superseded,
        Self::Expired,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Processing => "processing",
            Self::Applied => "applied",
            Self::Failed => "failed",
            Self::Unknown => "unknown",
            Self::Revoked => "revoked",
            Self::Superseded => "superseded",
            Self::Expired => "expired",
        }
    }

    pub fn from_db_str(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|status| status.as_str() == value)
    }
}

/// Kind of one durable operation intent (external Telegram effect).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OperationKind {
    Apply,
    Revoke,
    Undo,
    Restore,
    /// Historical rows from the operations migration; never written by
    /// current code, kept so `from_db_str` covers every stored value.
    Legacy,
}

impl OperationKind {
    pub const ALL: [Self; 5] = [Self::Apply, Self::Revoke, Self::Undo, Self::Restore, Self::Legacy];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Apply => "apply",
            Self::Revoke => "revoke",
            Self::Undo => "undo",
            Self::Restore => "restore",
            Self::Legacy => "legacy",
        }
    }

    pub fn from_db_str(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == value)
    }
}

/// Lifecycle status of one operation intent row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OperationStatus {
    Pending,
    Processing,
    Succeeded,
    Failed,
    Unknown,
}

impl OperationStatus {
    pub const ALL: [Self; 5] =
        [Self::Pending, Self::Processing, Self::Succeeded, Self::Failed, Self::Unknown];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Processing => "processing",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Unknown => "unknown",
        }
    }

    pub fn from_db_str(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|status| status.as_str() == value)
    }
}

/// Lifecycle status of one moderation batch row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BatchStatus {
    Accepted,
    Prepared,
    Running,
    Completed,
    Unknown,
}

impl BatchStatus {
    pub const ALL: [Self; 5] =
        [Self::Accepted, Self::Prepared, Self::Running, Self::Completed, Self::Unknown];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Prepared => "prepared",
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Unknown => "unknown",
        }
    }

    pub fn from_db_str(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|status| status.as_str() == value)
    }
}

/// Append-only audit event kind (`manual_moderation_events.event`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AuditEventKind {
    Requested,
    Applied,
    Failed,
    Unknown,
    Revoked,
    Superseded,
    UndoSkipped,
}

impl AuditEventKind {
    pub const ALL: [Self; 7] = [
        Self::Requested,
        Self::Applied,
        Self::Failed,
        Self::Unknown,
        Self::Revoked,
        Self::Superseded,
        Self::UndoSkipped,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Requested => "requested",
            Self::Applied => "applied",
            Self::Failed => "failed",
            Self::Unknown => "unknown",
            Self::Revoked => "revoked",
            Self::Superseded => "superseded",
            Self::UndoSkipped => "undo_skipped",
        }
    }

    pub fn from_db_str(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == value)
    }
}

/// One durable intent to prepare, owned strings (host adapters map their
/// borrowed preparations onto this shape).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preparation {
    pub batch_id: i64,
    pub chat_id: i64,
    pub target_user_id: i64,
    pub actor_user_id: i64,
    pub action: String,
    pub reason: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub automatic: bool,
}

/// Result of reserving one intent in the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedAction {
    pub id: i64,
    pub status: String,
    pub expires_at: Option<DateTime<Utc>>,
}

/// Classification of one Telegram effect attempt. This is the single
/// classification the executor consumes; adapters map transport errors
/// onto it (see `telegram_outcome_unknown` successors in adapters).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectOutcome {
    Applied,
    Rejected,
    Unknown,
}

/// Durable store port. The PostgreSQL implementation delegates to the
/// existing repo functions; the transaction/lock semantics stay inside
/// the adapter.
///
/// Reconciliation contract (audit B8-D23): if an executor future is
/// dropped after `start_prepared` succeeded but before a terminal mark,
/// the row stays `processing`. The host MUST reconcile stranded
/// `processing` rows (e.g. a sweeper moving them to `unknown`) — never
/// back to `pending`, because the Telegram effect may already have
/// landed. Executors surface `processing`/`unknown` rows as
/// [`TargetOutcome::Uncertain`] on redelivery and never re-apply.
#[async_trait]
pub trait ModerationStore: Send + Sync {
    /// Reserve all intents in one transaction. Return exactly one slot per
    /// preparation, in input order. Use `None` for an unreserved intent;
    /// never omit that slot or reorder the results.
    async fn prepare_batch(
        &self,
        preparations: &[Preparation],
    ) -> Result<Vec<Option<PreparedAction>>, Error>;

    async fn start_prepared(&self, action_id: i64) -> Result<bool, Error>;

    async fn mark_succeeded(&self, action_id: i64) -> Result<(), Error>;

    async fn mark_failed(
        &self,
        action_id: i64,
        outcome: EffectOutcome,
        details: &'static str,
    ) -> Result<(), Error>;
}

/// Telegram effect port: the only place transport errors are classified.
#[async_trait]
pub trait TelegramEffectPort: Send + Sync {
    async fn apply_mute(
        &self,
        target_user_id: i64,
        expires_at: Option<DateTime<Utc>>,
    ) -> EffectOutcome;

    async fn apply_ban(
        &self,
        target_user_id: i64,
        expires_at: Option<DateTime<Utc>>,
    ) -> EffectOutcome;
    /// Clear one previously applied restriction (`mute`/`ban` action
    /// strings as stored). Default: unsupported — adapters that drive
    /// revokes must override with the real effect (the bot supplies
    /// chat-default permissions for `mute` through its adapter).
    async fn clear_restriction(&self, _target_user_id: i64, _action: &str) -> EffectOutcome {
        EffectOutcome::Rejected
    }

    /// Undo a restriction: either clear it (no previous sanction) or
    /// restore the previous sanction after removing the current one.
    /// Default: unsupported.
    async fn restore_restriction(
        &self,
        _target_user_id: i64,
        _current_action: &str,
        _previous: Option<&PreviousAction>,
    ) -> EffectOutcome {
        EffectOutcome::Rejected
    }

    /// Re-apply a previously revoked sanction (undo of a revoke).
    /// Default: unsupported.
    async fn reapply_restriction(
        &self,
        _target_user_id: i64,
        _action: &str,
        _expires_at: Option<DateTime<Utc>>,
    ) -> EffectOutcome {
        EffectOutcome::Rejected
    }
}

/// One batch revoke intent: claim all targets first (one store
/// transaction in host adapters), then start/effect/finish per target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevokePreparation {
    pub batch_id: i64,
    pub chat_id: i64,
    pub target_user_ids: Vec<i64>,
    pub actor_user_id: i64,
    pub expected_action: String,
}

/// One claimed revoke operation with its sanction action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedRevoke {
    pub operation_id: i64,
    pub action_id: i64,
    pub action: String,
    pub operation_status: String,
}

/// Durable revoke store port. Claim semantics (existing-operation
/// reuse, inflight exclusion, active-restriction selection) stay in
/// the host adapter; this crate only drives the transitions.
///
/// Reconciliation contract (audit B8-D23): if an executor future is
/// dropped after `start_revoke` succeeded but before `finish_revoke`,
/// the operation stays `processing`. The host MUST reconcile stranded
/// `processing` operations to `unknown` — never back to `pending`;
/// executors surface `processing`/`unknown` as
/// [`RevokeOutcome::Uncertain`] and never re-apply the effect.
#[async_trait]
pub trait RevokeStore: Send + Sync {
    /// Claim all targets in one store transaction. Return exactly one
    /// slot per target, in input order (`None` for an unclaimed
    /// target); never omit or reorder slots — the executor drives and
    /// finishes each target with the slot at its position.
    async fn claim_revokes(
        &self,
        preparation: &RevokePreparation,
    ) -> Result<Vec<Option<PreparedRevoke>>, Error>;

    async fn start_revoke(&self, operation_id: i64) -> Result<bool, Error>;

    async fn finish_revoke(
        &self,
        batch_id: i64,
        action_id: i64,
        actor_user_id: i64,
        applied: bool,
        unknown: bool,
        reason: Option<&str>,
    ) -> Result<(), Error>;
}

/// Pure undo-claim decision inputs, loaded by the host store inside
/// its transaction. `expired` is computed by the caller against its
/// clock; everything else is a snapshot read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoClaimSnapshot {
    pub expired: bool,
    pub already_undone: bool,
    pub status: Option<ActionStatus>,
    pub action_kind: Option<SanctionKind>,
    pub was_revoked_by_target_batch: bool,
    pub existing_operation_present: bool,
    pub existing_operation_kind: Option<OperationKind>,
    pub existing_operation_status: Option<OperationStatus>,
    pub inflight: bool,
    pub active_restriction_exists: bool,
    pub is_latest_active: bool,
}

/// Outcome of deciding one undo claim. The host store applies the
/// corresponding mutation (expiry mark, warn status flip, operation
/// insert) — this enum only decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UndoDecision {
    Expired,
    Conflict,
    WarningRestored,
    WarningRevoked,
    RestrictionClaimed,
    RestrictionReapplyClaimed,
}

/// Deterministic undo-claim transition table, mirroring the host
/// store's historical branch order exactly:
///
/// expired → already-undone → status gate → warn restore/revoke →
/// existing-operation reuse → inflight → revoked-restriction
/// restore gate → latest-active gate → claim.
pub fn decide_undo_claim(snapshot: &UndoClaimSnapshot) -> UndoDecision {
    if snapshot.expired {
        return UndoDecision::Expired;
    }
    if snapshot.already_undone {
        return UndoDecision::Conflict;
    }
    let is_applied = snapshot.status == Some(ActionStatus::Applied);
    let is_revoked = snapshot.status == Some(ActionStatus::Revoked);
    if !(is_applied || (is_revoked && snapshot.was_revoked_by_target_batch)) {
        return UndoDecision::Conflict;
    }
    let is_warn = snapshot.action_kind == Some(SanctionKind::Warn);
    if is_revoked && is_warn {
        return UndoDecision::WarningRestored;
    }
    if is_warn {
        return UndoDecision::WarningRevoked;
    }
    if snapshot.existing_operation_present {
        return if snapshot.existing_operation_status == Some(OperationStatus::Pending) {
            if snapshot.existing_operation_kind == Some(OperationKind::Restore) {
                UndoDecision::RestrictionReapplyClaimed
            } else {
                UndoDecision::RestrictionClaimed
            }
        } else {
            UndoDecision::Conflict
        };
    }
    if snapshot.inflight {
        return UndoDecision::Conflict;
    }
    if is_revoked {
        return if snapshot.active_restriction_exists {
            UndoDecision::Conflict
        } else {
            UndoDecision::RestrictionReapplyClaimed
        };
    }
    if !snapshot.is_latest_active {
        return UndoDecision::Conflict;
    }
    UndoDecision::RestrictionClaimed
}

/// One batch warn intent. Escalation policy (threshold) stays with
/// the host store, which reports `should_escalate` per target; the
/// executor only aligns results to targets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WarnPreparation {
    pub batch_id: i64,
    pub chat_id: i64,
    pub target_user_ids: Vec<i64>,
    pub actor_user_id: i64,
    pub ttl: std::time::Duration,
    pub reason: Option<String>,
}

/// Store-side result of recording one warning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedWarning {
    pub action_id: i64,
    pub active_count: i64,
    pub should_escalate: bool,
}

/// Durable warn store port (recording only; escalation effects go
/// through the restriction executor in the host).
///
/// Contract (hunt hardening): `add_warnings` MUST record atomically
/// exactly one warning per target and return exactly one result per
/// target, in input order. It MUST be idempotent per `batch_id`:
/// redelivery of the same [`WarnPreparation`] — e.g. the executor
/// future was cancelled, or this call committed but its response was
/// lost — MUST return the already-recorded results without recording
/// duplicates. A store that appends on every call would inflate
/// `active_count` and trip escalation early on any retry.
#[async_trait]
pub trait WarnStore: Send + Sync {
    async fn add_warnings(
        &self,
        preparation: &WarnPreparation,
    ) -> Result<Vec<RecordedWarning>, Error>;
}

/// Per-target warn outcome aligned to the requested targets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WarnOutcome {
    pub user_id: i64,
    pub action_id: i64,
    pub active_count: i64,
    pub should_escalate: bool,
}

/// Record one warn batch through the store port and align outcomes
/// to `target_user_ids` positionally.
pub async fn execute_warn_batch<S>(
    store: &S,
    preparation: &WarnPreparation,
    target_user_ids: &[i64],
) -> Result<Vec<WarnOutcome>, Error>
where
    S: WarnStore,
{
    if preparation.target_user_ids != target_user_ids {
        return Err(Error::InvalidInput("warn preparation and targets must align".to_string()));
    }
    let recorded = store.add_warnings(preparation).await?;
    if recorded.len() != target_user_ids.len() {
        return Err(Error::InvalidInput("store returned misaligned warn results".to_string()));
    }
    Ok(target_user_ids
        .iter()
        .zip(recorded)
        .map(|(&user_id, warning)| WarnOutcome {
            user_id,
            action_id: warning.action_id,
            active_count: warning.active_count,
            should_escalate: warning.should_escalate,
        })
        .collect())
}

/// The superseded sanction an undo restores, if any (only the fields
/// the restore effect needs).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviousAction {
    pub action: String,
    pub expires_at: Option<DateTime<Utc>>,
}

/// One claimed undo ready to execute (claim decision already made by
/// the host store via `decide_undo_claim`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimedUndo {
    pub action_id: i64,
    pub user_id: i64,
    pub action: String,
    pub expires_at: Option<DateTime<Utc>>,
    pub reapply: bool,
}

/// Durable undo store port: previous-action lookup, start, finish.
///
/// Claim contract (hunt hardening): `start_undo` MUST atomically
/// revalidate the claim under the store transaction — the action is
/// still the latest active sanction for its user (no newer sanction
/// was applied since the claim was made) and no other undo/restore
/// is in flight on the same sanction chain — returning `false`
/// otherwise. From a successful `start_undo` until `finish_undo`
/// the host MUST exclude chain mutations (new sanctions, competing
/// undos) for that user; the executor re-reads `previous_action`
/// under the started claim and relies on this exclusion for the
/// snapshot the restore effect consumes.
///
/// Reconciliation contract (audit B8-D23): if an executor future is
/// dropped after `start_undo` succeeded but before `finish_undo`, the
/// operation stays `processing`. The host MUST reconcile stranded
/// `processing` operations to `unknown` — never back to `pending`;
/// executors never re-apply an effect whose outcome is unconfirmed.
#[async_trait]
pub trait UndoStore: Send + Sync {
    async fn previous_action(&self, action_id: i64) -> Result<Option<PreviousAction>, Error>;

    async fn start_undo(&self, undo_batch_id: i64, action_id: i64) -> Result<bool, Error>;

    async fn finish_undo(
        &self,
        undo_batch_id: i64,
        action_id: i64,
        actor_user_id: i64,
        succeeded: bool,
        unknown: bool,
        reapply: bool,
    ) -> Result<(), Error>;
}

/// Per-action result of executing claimed undos. Rendering texts from
/// these variants is the transport adapter's job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UndoExecutionOutcome {
    /// The store failed before this claim started; no Telegram effect
    /// was attempted and the rest of the batch still ran (audit B8-D22).
    NotStarted {
        user_id: i64,
    },
    /// Effect applied in Telegram, but recording the outcome failed;
    /// reconcile from Telegram state, do not retry blindly.
    AppliedUnrecorded {
        user_id: i64,
        reapply: bool,
    },
    AlreadyRunning {
        user_id: i64,
    },
    Restored {
        user_id: i64,
        previous_action: Option<String>,
    },
    Reapplied {
        user_id: i64,
        action: String,
    },
    Rejected {
        user_id: i64,
        reapply: bool,
    },
    Unknown {
        user_id: i64,
        reapply: bool,
    },
}

/// Execute claimed undos sequentially: previous probe (restore
/// path only) → start → previous re-fetch under the claim (restore
/// path only; the effect consumes this snapshot) → effect → finish.
/// Per-target store failures
/// do not abort the batch (audit B8-D22, uniform with the restriction
/// executor): a failed lookup/start yields
/// [`UndoExecutionOutcome::NotStarted`], a failed finish after an
/// applied effect yields [`UndoExecutionOutcome::AppliedUnrecorded`],
/// and remaining claims still run. Errors are logged with the target
/// user id; the batch itself only fails on misaligned input.
pub async fn execute_undo_claimed<S, T>(
    store: &S,
    telegram: &T,
    undo_batch_id: i64,
    actor_user_id: i64,
    claimed: &[ClaimedUndo],
) -> Result<Vec<UndoExecutionOutcome>, Error>
where
    S: UndoStore,
    T: TelegramEffectPort,
{
    let mut outcomes = Vec::with_capacity(claimed.len());
    for claim in claimed {
        let previous = if claim.reapply {
            None
        } else {
            match store.previous_action(claim.action_id).await {
                Ok(previous) => previous,
                Err(error) => {
                    tracing::error!(
                        %error,
                        target_user_id = claim.user_id,
                        "failed to load previous action for undo; continuing batch"
                    );
                    outcomes.push(UndoExecutionOutcome::NotStarted { user_id: claim.user_id });
                    continue;
                }
            }
        };
        match store.start_undo(undo_batch_id, claim.action_id).await {
            Ok(true) => {}
            Ok(false) => {
                outcomes.push(UndoExecutionOutcome::AlreadyRunning { user_id: claim.user_id });
                continue;
            }
            Err(error) => {
                tracing::error!(
                    %error,
                    target_user_id = claim.user_id,
                    "failed to start undo; continuing batch"
                );
                outcomes.push(UndoExecutionOutcome::NotStarted { user_id: claim.user_id });
                continue;
            }
        }
        // Hunt (moderation contract candidate 3): re-fetch the
        // previous-action snapshot under the started claim. The
        // pre-start fetch above is only a fail-fast probe; the
        // snapshot the restore effect consumes must be the one read
        // after `start_undo` claimed the chain, so a sanction applied
        // between the probe and the claim cannot make the executor
        // restore a predecessor that is no longer under the claim.
        // A failed re-fetch leaves the operation claimed (`processing`):
        // finish it as unknown (never silently retryable) and surface
        // Unknown without attempting any Telegram effect.
        let mut previous = previous;
        if !claim.reapply {
            match store.previous_action(claim.action_id).await {
                Ok(fresh) => previous = fresh,
                Err(error) => {
                    tracing::error!(
                        %error,
                        target_user_id = claim.user_id,
                        "failed to load previous action under undo claim; \
                         finishing as unknown without attempting the effect"
                    );
                    if let Err(finish_error) = store
                        .finish_undo(
                            undo_batch_id,
                            claim.action_id,
                            actor_user_id,
                            false,
                            true,
                            false,
                        )
                        .await
                    {
                        tracing::error!(
                            %finish_error,
                            target_user_id = claim.user_id,
                            "undo unknown finish could not be recorded; continuing batch"
                        );
                    }
                    outcomes.push(UndoExecutionOutcome::Unknown {
                        user_id: claim.user_id,
                        reapply: false,
                    });
                    continue;
                }
            }
        }
        let outcome = if claim.reapply {
            telegram.reapply_restriction(claim.user_id, &claim.action, claim.expires_at).await
        } else {
            telegram.restore_restriction(claim.user_id, &claim.action, previous.as_ref()).await
        };
        let (succeeded, unknown) = match outcome {
            EffectOutcome::Applied => (true, false),
            EffectOutcome::Rejected => (false, false),
            EffectOutcome::Unknown => (false, true),
        };
        let recorded_outcome = match outcome {
            EffectOutcome::Applied => {
                if claim.reapply {
                    UndoExecutionOutcome::Reapplied {
                        user_id: claim.user_id,
                        action: claim.action.clone(),
                    }
                } else {
                    UndoExecutionOutcome::Restored {
                        user_id: claim.user_id,
                        previous_action: previous.map(|prev| prev.action),
                    }
                }
            }
            EffectOutcome::Rejected => {
                UndoExecutionOutcome::Rejected { user_id: claim.user_id, reapply: claim.reapply }
            }
            EffectOutcome::Unknown => {
                UndoExecutionOutcome::Unknown { user_id: claim.user_id, reapply: claim.reapply }
            }
        };
        match store
            .finish_undo(
                undo_batch_id,
                claim.action_id,
                actor_user_id,
                succeeded,
                unknown,
                claim.reapply,
            )
            .await
        {
            Ok(()) => outcomes.push(recorded_outcome),
            Err(error) => {
                tracing::error!(
                    %error,
                    target_user_id = claim.user_id,
                    "undo effect outcome could not be recorded; continuing batch"
                );
                outcomes.push(match outcome {
                    EffectOutcome::Applied => UndoExecutionOutcome::AppliedUnrecorded {
                        user_id: claim.user_id,
                        reapply: claim.reapply,
                    },
                    _ => recorded_outcome,
                });
            }
        }
    }
    Ok(outcomes)
}

/// Per-target result of a revoke batch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RevokeOutcome {
    /// The store failed to start this target; no Telegram effect was
    /// attempted and the rest of the batch still ran (audit B8-D22).
    NotStarted {
        user_id: i64,
    },
    /// Cleared in Telegram, but recording the outcome failed; the
    /// operation must be reconciled, not blindly retried.
    RevokedUnrecorded {
        user_id: i64,
    },
    NoActiveMeasure {
        user_id: i64,
    },
    AlreadyRevoked {
        user_id: i64,
    },
    PreviouslyFailed {
        user_id: i64,
    },
    Uncertain {
        user_id: i64,
    },
    UnsupportedStatus {
        user_id: i64,
        status: String,
    },
    AlreadyRunning {
        user_id: i64,
    },
    Revoked {
        user_id: i64,
    },
    Rejected {
        user_id: i64,
    },
    Unknown {
        user_id: i64,
    },
}

/// Execute one revoke batch: claim all → start → clear effect →
/// finish, per target. Per-target store failures do not abort the
/// batch (audit B8-D22, uniform with the restriction executor):
/// a failed start yields [`RevokeOutcome::NotStarted`], a failed
/// finish after the effect landed yields
/// [`RevokeOutcome::RevokedUnrecorded`] for applied effects (the
/// operation then needs reconciliation, not a blind retry), and
/// remaining targets still run. Errors are logged with the target
/// user id; the batch itself only fails before the per-target loop
/// (claim/alignment errors).
pub async fn execute_revoke_batch<S, T>(
    store: &S,
    telegram: &T,
    preparation: &RevokePreparation,
    target_user_ids: &[i64],
    finish_reason: Option<&str>,
) -> Result<Vec<RevokeOutcome>, Error>
where
    S: RevokeStore,
    T: TelegramEffectPort,
{
    if preparation.target_user_ids.len() != target_user_ids.len()
        || preparation
            .target_user_ids
            .iter()
            .zip(target_user_ids)
            .any(|(expected, actual)| expected != actual)
    {
        return Err(Error::InvalidInput("revoke preparation and targets must align".to_string()));
    }
    let claimed = store.claim_revokes(preparation).await?;
    if claimed.len() != target_user_ids.len() {
        return Err(Error::InvalidInput("store returned misaligned revoke claims".to_string()));
    }
    let mut outcomes = Vec::with_capacity(target_user_ids.len());
    for (&user_id, prepared) in target_user_ids.iter().zip(claimed) {
        let Some(prepared) = prepared else {
            outcomes.push(RevokeOutcome::NoActiveMeasure { user_id });
            continue;
        };
        match prepared.operation_status.as_str() {
            "succeeded" => {
                outcomes.push(RevokeOutcome::AlreadyRevoked { user_id });
                continue;
            }
            "failed" => {
                outcomes.push(RevokeOutcome::PreviouslyFailed { user_id });
                continue;
            }
            "unknown" | "processing" => {
                outcomes.push(RevokeOutcome::Uncertain { user_id });
                continue;
            }
            "pending" => {}
            status => {
                outcomes
                    .push(RevokeOutcome::UnsupportedStatus { user_id, status: status.to_string() });
                continue;
            }
        }
        match store.start_revoke(prepared.operation_id).await {
            Ok(true) => {}
            Ok(false) => {
                outcomes.push(RevokeOutcome::AlreadyRunning { user_id });
                continue;
            }
            Err(error) => {
                tracing::error!(
                    %error,
                    target_user_id = user_id,
                    "failed to start revoke; continuing batch"
                );
                outcomes.push(RevokeOutcome::NotStarted { user_id });
                continue;
            }
        }
        let outcome = telegram.clear_restriction(user_id, &prepared.action).await;
        let (applied, unknown) = match outcome {
            EffectOutcome::Applied => (true, false),
            EffectOutcome::Rejected => (false, false),
            EffectOutcome::Unknown => (false, true),
        };
        let recorded_outcome = match outcome {
            EffectOutcome::Applied => RevokeOutcome::Revoked { user_id },
            EffectOutcome::Rejected => RevokeOutcome::Rejected { user_id },
            EffectOutcome::Unknown => RevokeOutcome::Unknown { user_id },
        };
        match store
            .finish_revoke(
                preparation.batch_id,
                prepared.action_id,
                preparation.actor_user_id,
                applied,
                unknown,
                finish_reason,
            )
            .await
        {
            Ok(()) => outcomes.push(recorded_outcome),
            Err(error) => {
                tracing::error!(
                    %error,
                    target_user_id = user_id,
                    "revoke effect outcome could not be recorded; continuing batch"
                );
                outcomes.push(match outcome {
                    EffectOutcome::Applied => RevokeOutcome::RevokedUnrecorded { user_id },
                    _ => recorded_outcome,
                });
            }
        }
    }
    Ok(outcomes)
}

/// Per-target result of an executor run. Rendering texts from these
/// variants is the transport adapter's job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetOutcome {
    /// A restriction is already active; nothing was prepared.
    AlreadyLimited { user_id: i64 },
    /// The same action was already applied earlier.
    AlreadyApplied { user_id: i64, expires_at: Option<DateTime<Utc>> },
    /// A previous attempt was definitively rejected by Telegram.
    PreviouslyFailed { user_id: i64 },
    /// Previous outcome is unconfirmed; repeating is forbidden.
    Uncertain { user_id: i64 },
    /// Prepared row carries a status this executor does not drive.
    UnsupportedStatus { user_id: i64, status: String },
    /// Another handler already started this action.
    AlreadyRunning { user_id: i64 },
    /// The store failed to start this target; no Telegram effect was
    /// attempted and the rest of the batch still ran (audit B8-D22).
    NotStarted { user_id: i64 },
    /// Applied in Telegram and recorded.
    Applied { user_id: i64, expires_at: Option<DateTime<Utc>> },
    /// Applied in Telegram, but recording the outcome failed; the
    /// action must be reconciled from Telegram state, not retried.
    AppliedUnrecorded { user_id: i64 },
    /// Telegram definitively rejected the action.
    Rejected { user_id: i64 },
    /// Telegram outcome is uncertain.
    Unknown { user_id: i64 },
}

/// Execute one restriction batch through store + Telegram ports.
///
/// The slices must have equal lengths and each preparation's target user
/// ID must match the ID at the same position. Preparations must belong to
/// one batch and chat, and their recorded action must match `kind`. The
/// caller must bind the Telegram port to that chat. Warnings use
/// [`execute_warn_batch`].
///
/// All intents are reserved in one store transaction before the first
/// Telegram effect. The response must have the same number of slots in
/// input order (including `None`).
/// A malformed response prevents starting any action but does not roll
/// back reservations already made by the store.
///
/// Per-target store failures do not abort the batch (audit B8-D22): a
/// failed `start_prepared` yields [`TargetOutcome::NotStarted`] (no
/// effect attempted) and remaining targets still run; outcome-recording
/// failures after an applied effect yield
/// [`TargetOutcome::AppliedUnrecorded`] as before.
pub async fn execute_restriction_batch<S, T>(
    store: &S,
    telegram: &T,
    preparations: &[Preparation],
    target_user_ids: &[i64],
    kind: SanctionKind,
) -> Result<Vec<TargetOutcome>, Error>
where
    S: ModerationStore,
    T: TelegramEffectPort,
{
    if preparations.len() != target_user_ids.len() {
        return Err(Error::InvalidInput("preparations and targets must align".to_string()));
    }
    if preparations
        .iter()
        .zip(target_user_ids)
        .any(|(preparation, &user_id)| preparation.target_user_id != user_id)
    {
        return Err(Error::InvalidInput("preparation target IDs must match in order".to_string()));
    }
    let apply_ban = match kind {
        SanctionKind::Ban => true,
        SanctionKind::Mute | SanctionKind::AutoMute => false,
        SanctionKind::Warn => {
            return Err(Error::InvalidInput("warning is not a restriction".to_string()));
        }
    };
    if preparations.iter().any(|preparation| preparation.action != kind.as_str()) {
        return Err(Error::InvalidInput(
            "preparation action must match the restriction kind".to_string(),
        ));
    }
    if preparations.first().is_some_and(|first| {
        preparations.iter().skip(1).any(|preparation| {
            (preparation.batch_id, preparation.chat_id) != (first.batch_id, first.chat_id)
        })
    }) {
        return Err(Error::InvalidInput(
            "preparations must belong to the same batch and chat".to_string(),
        ));
    }
    let prepared = store.prepare_batch(preparations).await?;
    if prepared.len() != preparations.len() {
        return Err(Error::Store("prepare_batch returned the wrong number of slots".to_string()));
    }
    let mut outcomes = Vec::with_capacity(target_user_ids.len());
    for (&user_id, prepared) in target_user_ids.iter().zip(prepared) {
        let Some(prepared) = prepared else {
            outcomes.push(TargetOutcome::AlreadyLimited { user_id });
            continue;
        };
        let action_id = prepared.id;
        let expires_at = prepared.expires_at;
        match ActionStatus::from_db_str(&prepared.status) {
            Some(ActionStatus::Applied) => {
                outcomes.push(TargetOutcome::AlreadyApplied { user_id, expires_at });
                continue;
            }
            Some(ActionStatus::Failed) => {
                outcomes.push(TargetOutcome::PreviouslyFailed { user_id });
                continue;
            }
            Some(ActionStatus::Unknown | ActionStatus::Processing) => {
                outcomes.push(TargetOutcome::Uncertain { user_id });
                continue;
            }
            Some(ActionStatus::Pending) => {}
            _ => {
                outcomes.push(TargetOutcome::UnsupportedStatus {
                    user_id,
                    status: prepared.status.clone(),
                });
                continue;
            }
        }
        match store.start_prepared(action_id).await {
            Ok(true) => {}
            Ok(false) => {
                outcomes.push(TargetOutcome::AlreadyRunning { user_id });
                continue;
            }
            Err(error) => {
                tracing::error!(
                    %error,
                    target_user_id = user_id,
                    "failed to start moderation action; continuing batch"
                );
                outcomes.push(TargetOutcome::NotStarted { user_id });
                continue;
            }
        }
        let outcome = if apply_ban {
            telegram.apply_ban(user_id, expires_at).await
        } else {
            telegram.apply_mute(user_id, expires_at).await
        };
        match outcome {
            EffectOutcome::Applied => match store.mark_succeeded(action_id).await {
                Ok(()) => outcomes.push(TargetOutcome::Applied { user_id, expires_at }),
                Err(error) => {
                    tracing::error!(
                        %error,
                        target_user_id = user_id,
                        "Telegram action succeeded but audit finalization failed"
                    );
                    outcomes.push(TargetOutcome::AppliedUnrecorded { user_id });
                }
            },
            EffectOutcome::Rejected | EffectOutcome::Unknown => {
                let unknown = outcome == EffectOutcome::Unknown;
                if let Err(store_error) = store
                    .mark_failed(
                        action_id,
                        outcome,
                        if unknown {
                            "telegram outcome uncertain"
                        } else {
                            "telegram rejected action"
                        },
                    )
                    .await
                {
                    tracing::error!(%store_error, target_user_id = user_id, "failed to persist moderation outcome");
                }
                outcomes.push(if unknown {
                    TargetOutcome::Unknown { user_id }
                } else {
                    TargetOutcome::Rejected { user_id }
                });
            }
        }
    }
    Ok(outcomes)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    #[derive(Default)]
    struct FakeStore {
        prepared: Vec<Option<PreparedAction>>,
        start_result: bool,
        fail_on_succeed: bool,
        fail_on_mark_failed: bool,
        fail_start_ids: Vec<i64>,
        calls: Arc<Mutex<Vec<String>>>,
    }

    impl FakeStore {
        fn record(&self, entry: String) {
            self.calls.lock().unwrap().push(entry);
        }
    }

    #[async_trait]
    impl ModerationStore for FakeStore {
        async fn prepare_batch(
            &self,
            _preparations: &[Preparation],
        ) -> Result<Vec<Option<PreparedAction>>, Error> {
            self.record("prepare".to_string());
            Ok(self.prepared.clone())
        }

        async fn start_prepared(&self, action_id: i64) -> Result<bool, Error> {
            self.record(format!("start:{action_id}"));
            if self.fail_start_ids.contains(&action_id) {
                return Err(Error::Store("store unavailable".to_string()));
            }
            Ok(self.start_result)
        }

        async fn mark_succeeded(&self, action_id: i64) -> Result<(), Error> {
            self.record(format!("succeed:{action_id}"));
            if self.fail_on_succeed {
                return Err(Error::Store("store unavailable".to_string()));
            }
            Ok(())
        }

        async fn mark_failed(
            &self,
            action_id: i64,
            outcome: EffectOutcome,
            details: &'static str,
        ) -> Result<(), Error> {
            self.record(format!("fail:{action_id}:{outcome:?}:{details}"));
            if self.fail_on_mark_failed {
                return Err(Error::Store("store unavailable".to_string()));
            }
            Ok(())
        }
    }

    struct FakeTelegram {
        outcome: EffectOutcome,
        calls: Arc<Mutex<Vec<String>>>,
    }

    #[async_trait]
    impl TelegramEffectPort for FakeTelegram {
        async fn apply_mute(
            &self,
            target_user_id: i64,
            expires_at: Option<DateTime<Utc>>,
        ) -> EffectOutcome {
            self.calls
                .lock()
                .unwrap()
                .push(format!("mute:{target_user_id}:{}", expires_at.is_some()));
            self.outcome
        }

        async fn apply_ban(
            &self,
            target_user_id: i64,
            expires_at: Option<DateTime<Utc>>,
        ) -> EffectOutcome {
            self.calls
                .lock()
                .unwrap()
                .push(format!("ban:{target_user_id}:{}", expires_at.is_some()));
            self.outcome
        }
    }

    fn prepared(id: i64, status: &str) -> Option<PreparedAction> {
        Some(PreparedAction { id, status: status.to_string(), expires_at: None })
    }

    fn preparations(target_user_ids: &[i64]) -> Vec<Preparation> {
        target_user_ids
            .iter()
            .map(|&target_user_id| Preparation {
                batch_id: 1,
                chat_id: -100,
                target_user_id,
                actor_user_id: 9,
                action: "mute".to_string(),
                reason: None,
                expires_at: None,
                automatic: false,
            })
            .collect()
    }

    #[tokio::test]
    async fn target_id_mismatch_does_not_prepare_or_apply() {
        let store = FakeStore::default();
        let telegram = FakeTelegram { outcome: EffectOutcome::Applied, calls: Arc::default() };
        let result = execute_restriction_batch(
            &store,
            &telegram,
            &preparations(&[41, 42]),
            &[42, 41],
            SanctionKind::Mute,
        )
        .await;

        assert!(matches!(result, Err(Error::InvalidInput(_))));
        assert!(store.calls.lock().unwrap().is_empty());
        assert!(telegram.calls.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn invalid_restriction_inputs_never_reach_ports() {
        let aligned = preparations(&[41, 42]);

        let mut warn = aligned.clone();
        for preparation in &mut warn {
            preparation.action = SanctionKind::Warn.as_str().into();
        }
        let mut mixed_batches = aligned.clone();
        mixed_batches[1].batch_id += 1;
        let mut mixed_chats = aligned.clone();
        mixed_chats[1].chat_id -= 1;

        for (case, preparations, kind) in [
            ("warning", warn, SanctionKind::Warn),
            ("mismatched action", aligned, SanctionKind::Ban),
            ("mixed batches", mixed_batches, SanctionKind::Mute),
            ("mixed chats", mixed_chats, SanctionKind::Mute),
        ] {
            let store = FakeStore::default();
            let telegram = FakeTelegram { outcome: EffectOutcome::Applied, calls: Arc::default() };
            let result =
                execute_restriction_batch(&store, &telegram, &preparations, &[41, 42], kind).await;

            assert!(matches!(result, Err(Error::InvalidInput(_))), "{case}: {result:?}");
            assert!(store.calls.lock().unwrap().is_empty(), "{case}");
            assert!(telegram.calls.lock().unwrap().is_empty(), "{case}");
        }
    }

    #[tokio::test]
    async fn auto_mute_records_success_and_calls_mute_once() {
        let store = FakeStore {
            prepared: vec![prepared(11, "pending")],
            start_result: true,
            ..FakeStore::default()
        };
        let telegram = FakeTelegram { outcome: EffectOutcome::Applied, calls: Arc::default() };
        let mut preparations = preparations(&[42]);
        preparations[0].action = SanctionKind::AutoMute.as_str().into();
        preparations[0].automatic = true;
        let outcomes = execute_restriction_batch(
            &store,
            &telegram,
            &preparations,
            &[42],
            SanctionKind::AutoMute,
        )
        .await
        .unwrap();
        assert_eq!(outcomes, [TargetOutcome::Applied { user_id: 42, expires_at: None }]);
        assert_eq!(*store.calls.lock().unwrap(), ["prepare", "start:11", "succeed:11"]);
        assert_eq!(*telegram.calls.lock().unwrap(), ["mute:42:false"]);
    }

    #[tokio::test]
    async fn wrong_store_slot_count_does_not_start_or_apply() {
        for slot_count in [1, 3] {
            let store = FakeStore {
                prepared: vec![prepared(11, "pending"); slot_count],
                start_result: true,
                ..FakeStore::default()
            };
            let telegram = FakeTelegram { outcome: EffectOutcome::Applied, calls: Arc::default() };
            let result = execute_restriction_batch(
                &store,
                &telegram,
                &preparations(&[41, 42]),
                &[41, 42],
                SanctionKind::Mute,
            )
            .await;

            assert!(matches!(result, Err(Error::Store(_))));
            assert_eq!(*store.calls.lock().unwrap(), ["prepare"]);
            assert!(telegram.calls.lock().unwrap().is_empty());
        }
    }

    #[tokio::test]
    async fn applied_path_records_success_and_calls_telegram_once() {
        let store_calls = Arc::new(Mutex::new(Vec::new()));
        let telegram_calls = Arc::new(Mutex::new(Vec::new()));
        let store = FakeStore {
            prepared: vec![prepared(11, "pending")],
            start_result: true,
            fail_on_succeed: false,
            fail_on_mark_failed: false,
            fail_start_ids: vec![],
            calls: store_calls.clone(),
        };
        let telegram =
            FakeTelegram { outcome: EffectOutcome::Applied, calls: telegram_calls.clone() };
        let outcomes = execute_restriction_batch(
            &store,
            &telegram,
            &preparations(&[42]),
            &[42],
            SanctionKind::Mute,
        )
        .await
        .unwrap();
        assert_eq!(outcomes, vec![TargetOutcome::Applied { user_id: 42, expires_at: None }]);
        assert_eq!(*store_calls.lock().unwrap(), ["prepare", "start:11", "succeed:11"]);
        assert_eq!(*telegram_calls.lock().unwrap(), ["mute:42:false"]);
    }

    #[tokio::test]
    async fn rejected_and_unknown_map_to_mark_failed_details() {
        for (outcome, expected_call, expected) in [
            (
                EffectOutcome::Rejected,
                "fail:11:Rejected:telegram rejected action",
                TargetOutcome::Rejected { user_id: 42 },
            ),
            (
                EffectOutcome::Unknown,
                "fail:11:Unknown:telegram outcome uncertain",
                TargetOutcome::Unknown { user_id: 42 },
            ),
        ] {
            let store_calls = Arc::new(Mutex::new(Vec::new()));
            let telegram_calls = Arc::new(Mutex::new(Vec::new()));
            let store = FakeStore {
                prepared: vec![prepared(11, "pending")],
                start_result: true,
                fail_on_succeed: false,
                fail_on_mark_failed: false,
                fail_start_ids: vec![],
                calls: store_calls.clone(),
            };
            let telegram = FakeTelegram { outcome, calls: telegram_calls.clone() };
            let mut preparations = preparations(&[42]);
            preparations[0].action = SanctionKind::Ban.as_str().into();
            let outcomes = execute_restriction_batch(
                &store,
                &telegram,
                &preparations,
                &[42],
                SanctionKind::Ban,
            )
            .await
            .unwrap();
            assert_eq!(outcomes, vec![expected]);
            assert_eq!(*store_calls.lock().unwrap(), ["prepare", "start:11", expected_call]);
            assert_eq!(*telegram_calls.lock().unwrap(), ["ban:42:false"]);
        }
    }

    #[tokio::test]
    async fn non_pending_statuses_never_reach_telegram() {
        let store = FakeStore {
            prepared: vec![
                None,
                prepared(12, "applied"),
                prepared(13, "failed"),
                prepared(14, "unknown"),
                prepared(15, "processing"),
                prepared(16, "weird"),
            ],
            start_result: true,
            fail_on_succeed: false,
            fail_on_mark_failed: false,
            fail_start_ids: vec![],
            calls: Arc::new(Mutex::new(Vec::new())),
        };
        let telegram_calls = Arc::new(Mutex::new(Vec::new()));
        let telegram =
            FakeTelegram { outcome: EffectOutcome::Applied, calls: telegram_calls.clone() };
        let outcomes = execute_restriction_batch(
            &store,
            &telegram,
            &preparations(&[1, 2, 3, 4, 5, 6]),
            &[1, 2, 3, 4, 5, 6],
            SanctionKind::Mute,
        )
        .await
        .unwrap();
        assert!(telegram_calls.lock().unwrap().is_empty());
        assert!(matches!(outcomes[0], TargetOutcome::AlreadyLimited { .. }));
        assert!(matches!(outcomes[1], TargetOutcome::AlreadyApplied { .. }));
        assert!(matches!(outcomes[2], TargetOutcome::PreviouslyFailed { .. }));
        assert!(matches!(outcomes[3], TargetOutcome::Uncertain { .. }));
        assert!(matches!(outcomes[4], TargetOutcome::Uncertain { .. }));
        assert!(matches!(
            outcomes[5],
            TargetOutcome::UnsupportedStatus { ref status, .. } if status == "weird"
        ));
    }

    #[tokio::test]
    async fn start_conflict_and_unrecorded_success_outcomes() {
        let store = FakeStore {
            prepared: vec![prepared(11, "pending")],
            start_result: false,
            fail_on_succeed: false,
            fail_on_mark_failed: false,
            fail_start_ids: vec![],
            calls: Arc::new(Mutex::new(Vec::new())),
        };
        let telegram_calls = Arc::new(Mutex::new(Vec::new()));
        let telegram =
            FakeTelegram { outcome: EffectOutcome::Applied, calls: telegram_calls.clone() };
        let outcomes = execute_restriction_batch(
            &store,
            &telegram,
            &preparations(&[42]),
            &[42],
            SanctionKind::Mute,
        )
        .await
        .unwrap();
        assert!(matches!(outcomes[0], TargetOutcome::AlreadyRunning { .. }));
        assert!(
            telegram_calls.lock().unwrap().is_empty(),
            "start conflict must not reach Telegram"
        );

        let store = FakeStore {
            prepared: vec![prepared(11, "pending")],
            start_result: true,
            fail_on_succeed: true,
            fail_on_mark_failed: false,
            fail_start_ids: vec![],
            calls: Arc::new(Mutex::new(Vec::new())),
        };
        let outcomes = execute_restriction_batch(
            &store,
            &telegram,
            &preparations(&[42]),
            &[42],
            SanctionKind::Mute,
        )
        .await
        .unwrap();
        assert!(matches!(outcomes[0], TargetOutcome::AppliedUnrecorded { .. }));
    }
    #[tokio::test]
    async fn mark_failed_store_error_still_returns_classified_outcome() {
        let store = FakeStore {
            prepared: vec![prepared(11, "pending")],
            start_result: true,
            fail_on_succeed: false,
            fail_on_mark_failed: true,
            fail_start_ids: vec![],
            calls: Arc::new(Mutex::new(Vec::new())),
        };
        let telegram = FakeTelegram {
            outcome: EffectOutcome::Unknown,
            calls: Arc::new(Mutex::new(Vec::new())),
        };
        let outcomes = execute_restriction_batch(
            &store,
            &telegram,
            &preparations(&[42]),
            &[42],
            SanctionKind::Mute,
        )
        .await
        .unwrap();
        assert_eq!(outcomes, vec![TargetOutcome::Unknown { user_id: 42 }]);
    }

    #[tokio::test]
    async fn expires_at_flows_to_telegram_and_applied_outcome() {
        let expires = DateTime::from_timestamp(1_800_000_000, 0);
        let store = FakeStore {
            prepared: vec![Some(PreparedAction {
                id: 11,
                status: "pending".to_string(),
                expires_at: expires,
            })],
            start_result: true,
            fail_on_succeed: false,
            fail_on_mark_failed: false,
            fail_start_ids: vec![],
            calls: Arc::new(Mutex::new(Vec::new())),
        };
        let telegram_calls = Arc::new(Mutex::new(Vec::new()));
        let telegram =
            FakeTelegram { outcome: EffectOutcome::Applied, calls: telegram_calls.clone() };
        let outcomes = execute_restriction_batch(
            &store,
            &telegram,
            &preparations(&[42]),
            &[42],
            SanctionKind::Mute,
        )
        .await
        .unwrap();
        assert_eq!(outcomes, vec![TargetOutcome::Applied { user_id: 42, expires_at: expires }]);
        assert_eq!(*telegram_calls.lock().unwrap(), ["mute:42:true"]);
    }
    #[test]
    fn target_ref_validates_identities() {
        assert_eq!(TargetRef::user(42).unwrap().user_id(), Some(42));
        assert!(TargetRef::user(42).unwrap().is_user());
        assert!(TargetRef::user(0).is_err());
        assert!(TargetRef::user(-5).is_err());
        assert_eq!(TargetRef::sender_chat(-1001).unwrap().sender_chat_id(), Some(-1001));
        assert!(TargetRef::sender_chat(-1001).unwrap().is_sender_chat());
        assert!(TargetRef::sender_chat(42).is_err());
        assert!(TargetRef::sender_chat(0).is_err());
        assert_eq!(TargetRef::User(42).sender_chat_id(), None);
        assert_eq!(TargetRef::SenderChat(-1).user_id(), None);
    }

    #[test]
    fn batch_target_wire_format_is_pinned() {
        let username = BatchTarget::username(42, "artem".to_string());
        assert_eq!(
            serde_json::to_string(&username).unwrap(),
            r#"{"user_id":42,"resolution_source":"username","requested_username":"artem"}"#
        );
        let numeric = BatchTarget::numeric(7);
        assert_eq!(
            serde_json::to_string(&numeric).unwrap(),
            r#"{"user_id":7,"resolution_source":"user_id"}"#
        );
        let decoded: BatchTarget =
            serde_json::from_str(&serde_json::to_string(&username).unwrap()).unwrap();
        assert_eq!(decoded, username);
        assert_eq!(decoded.target_ref(), TargetRef::User(42));
        assert_eq!(decoded.requested_username(), Some("artem"));
        assert_eq!(BatchTarget::reply(9).requested_username(), None);
    }
    #[derive(Default)]
    struct FakeRevokeStore {
        claimed: Vec<Option<PreparedRevoke>>,
        start_result: bool,
        fail_on_finish: bool,
        fail_finish_ids: Vec<i64>,
        fail_start_ids: Vec<i64>,
        calls: Arc<Mutex<Vec<String>>>,
    }

    impl FakeRevokeStore {
        fn record(&self, entry: String) {
            self.calls.lock().unwrap().push(entry);
        }
    }

    #[async_trait]
    impl RevokeStore for FakeRevokeStore {
        async fn claim_revokes(
            &self,
            prepared: &RevokePreparation,
        ) -> Result<Vec<Option<PreparedRevoke>>, Error> {
            self.record(format!("claim:{}", prepared.target_user_ids.len()));
            Ok(self.claimed.clone())
        }

        async fn start_revoke(&self, operation_id: i64) -> Result<bool, Error> {
            self.record(format!("start:{operation_id}"));
            if self.fail_start_ids.contains(&operation_id) {
                return Err(Error::Store("store unavailable".to_string()));
            }
            Ok(self.start_result)
        }

        async fn finish_revoke(
            &self,
            batch_id: i64,
            action_id: i64,
            actor_user_id: i64,
            applied: bool,
            unknown: bool,
            reason: Option<&str>,
        ) -> Result<(), Error> {
            self.record(format!(
                "finish:{batch_id}:{action_id}:{actor_user_id}:{applied}:{unknown}:{}",
                reason.unwrap_or("-")
            ));
            if self.fail_on_finish || self.fail_finish_ids.contains(&action_id) {
                return Err(Error::Store("store unavailable".to_string()));
            }
            Ok(())
        }
    }

    struct FakeRevokeTelegram {
        clear_outcome: EffectOutcome,
        calls: Arc<Mutex<Vec<String>>>,
    }

    #[async_trait]
    impl TelegramEffectPort for FakeRevokeTelegram {
        async fn apply_mute(
            &self,
            _target_user_id: i64,
            _expires_at: Option<DateTime<Utc>>,
        ) -> EffectOutcome {
            EffectOutcome::Rejected
        }

        async fn apply_ban(
            &self,
            _target_user_id: i64,
            _expires_at: Option<DateTime<Utc>>,
        ) -> EffectOutcome {
            EffectOutcome::Rejected
        }

        async fn clear_restriction(&self, target_user_id: i64, action: &str) -> EffectOutcome {
            self.calls.lock().unwrap().push(format!("clear:{target_user_id}:{action}"));
            self.clear_outcome
        }
    }

    fn revoke_preparation() -> RevokePreparation {
        RevokePreparation {
            batch_id: 5,
            chat_id: -100,
            target_user_ids: vec![42],
            actor_user_id: 9,
            expected_action: "mute".to_string(),
        }
    }

    fn prepared_revoke(operation_status: &str) -> Option<PreparedRevoke> {
        Some(PreparedRevoke {
            operation_id: 21,
            action_id: 11,
            action: "mute".to_string(),
            operation_status: operation_status.to_string(),
        })
    }

    #[tokio::test]
    async fn revoke_applied_path_starts_clears_and_finishes() {
        let store_calls = Arc::new(Mutex::new(Vec::new()));
        let telegram_calls = Arc::new(Mutex::new(Vec::new()));
        let store = FakeRevokeStore {
            claimed: vec![prepared_revoke("pending")],
            start_result: true,
            fail_on_finish: false,
            fail_finish_ids: vec![],
            fail_start_ids: vec![],
            calls: store_calls.clone(),
        };
        let telegram = FakeRevokeTelegram {
            clear_outcome: EffectOutcome::Applied,
            calls: telegram_calls.clone(),
        };
        let preparation = revoke_preparation();
        let outcomes = execute_revoke_batch(&store, &telegram, &preparation, &[42], Some("done"))
            .await
            .unwrap();
        assert_eq!(outcomes, vec![RevokeOutcome::Revoked { user_id: 42 }]);
        assert_eq!(
            *store_calls.lock().unwrap(),
            ["claim:1", "start:21", "finish:5:11:9:true:false:done"]
        );
        assert_eq!(*telegram_calls.lock().unwrap(), ["clear:42:mute"]);
    }

    #[tokio::test]
    async fn revoke_non_pending_statuses_never_reach_telegram() {
        let store = FakeRevokeStore {
            claimed: vec![
                None,
                prepared_revoke("succeeded"),
                prepared_revoke("failed"),
                prepared_revoke("unknown"),
                prepared_revoke("processing"),
                prepared_revoke("weird"),
            ],
            start_result: true,
            fail_on_finish: false,
            fail_finish_ids: vec![],
            fail_start_ids: vec![],
            calls: Arc::new(Mutex::new(Vec::new())),
        };
        let telegram_calls = Arc::new(Mutex::new(Vec::new()));
        let telegram = FakeRevokeTelegram {
            clear_outcome: EffectOutcome::Applied,
            calls: telegram_calls.clone(),
        };
        let mut preparation = revoke_preparation();
        preparation.target_user_ids = vec![1, 2, 3, 4, 5, 6];
        let outcomes =
            execute_revoke_batch(&store, &telegram, &preparation, &[1, 2, 3, 4, 5, 6], None)
                .await
                .unwrap();
        assert_eq!(
            outcomes,
            vec![
                RevokeOutcome::NoActiveMeasure { user_id: 1 },
                RevokeOutcome::AlreadyRevoked { user_id: 2 },
                RevokeOutcome::PreviouslyFailed { user_id: 3 },
                RevokeOutcome::Uncertain { user_id: 4 },
                RevokeOutcome::Uncertain { user_id: 5 },
                RevokeOutcome::UnsupportedStatus { user_id: 6, status: "weird".to_string() },
            ]
        );
        assert!(telegram_calls.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn revoke_rejected_unknown_and_start_race_map_to_finish_flags() {
        for (clear_outcome, expected_call, expected) in [
            (
                EffectOutcome::Rejected,
                "finish:5:11:9:false:false:-",
                RevokeOutcome::Rejected { user_id: 42 },
            ),
            (
                EffectOutcome::Unknown,
                "finish:5:11:9:false:true:-",
                RevokeOutcome::Unknown { user_id: 42 },
            ),
        ] {
            let store_calls = Arc::new(Mutex::new(Vec::new()));
            let store = FakeRevokeStore {
                claimed: vec![prepared_revoke("pending")],
                start_result: true,
                fail_on_finish: false,
                fail_finish_ids: vec![],
                fail_start_ids: vec![],
                calls: store_calls.clone(),
            };
            let telegram =
                FakeRevokeTelegram { clear_outcome, calls: Arc::new(Mutex::new(Vec::new())) };
            let preparation = revoke_preparation();
            let outcomes =
                execute_revoke_batch(&store, &telegram, &preparation, &[42], None).await.unwrap();
            assert_eq!(outcomes, vec![expected]);
            assert_eq!(*store_calls.lock().unwrap(), ["claim:1", "start:21", expected_call]);
        }

        let store = FakeRevokeStore {
            claimed: vec![prepared_revoke("pending")],
            start_result: false,
            fail_on_finish: false,
            fail_finish_ids: vec![],
            fail_start_ids: vec![],
            calls: Arc::new(Mutex::new(Vec::new())),
        };
        let telegram = FakeRevokeTelegram {
            clear_outcome: EffectOutcome::Applied,
            calls: Arc::new(Mutex::new(Vec::new())),
        };
        let preparation = revoke_preparation();
        let outcomes =
            execute_revoke_batch(&store, &telegram, &preparation, &[42], None).await.unwrap();
        assert_eq!(outcomes, vec![RevokeOutcome::AlreadyRunning { user_id: 42 }]);

        let store = FakeRevokeStore {
            claimed: vec![prepared_revoke("pending")],
            start_result: true,
            fail_on_finish: true,
            fail_finish_ids: vec![],
            fail_start_ids: vec![],
            calls: Arc::new(Mutex::new(Vec::new())),
        };
        let preparation = revoke_preparation();
        // B8-D22: finish failure after an applied effect records
        // RevokedUnrecorded instead of aborting the batch with Err.
        let outcomes =
            execute_revoke_batch(&store, &telegram, &preparation, &[42], None).await.unwrap();
        assert_eq!(outcomes, vec![RevokeOutcome::RevokedUnrecorded { user_id: 42 }]);
    }
    struct FakeWarnStore {
        recorded: Vec<RecordedWarning>,
    }

    #[async_trait]
    impl WarnStore for FakeWarnStore {
        async fn add_warnings(
            &self,
            _preparation: &WarnPreparation,
        ) -> Result<Vec<RecordedWarning>, Error> {
            Ok(self.recorded.clone())
        }
    }

    #[tokio::test]
    async fn warn_batch_aligns_outcomes_and_escalation_flags() {
        let store = FakeWarnStore {
            recorded: vec![
                RecordedWarning { action_id: 11, active_count: 1, should_escalate: false },
                RecordedWarning { action_id: 12, active_count: 3, should_escalate: true },
            ],
        };
        let preparation = WarnPreparation {
            batch_id: 5,
            chat_id: -100,
            target_user_ids: vec![42, 43],
            actor_user_id: 9,
            ttl: std::time::Duration::from_secs(60),
            reason: Some("spam".to_string()),
        };
        let outcomes = execute_warn_batch(&store, &preparation, &[42, 43]).await.unwrap();
        assert_eq!(
            outcomes,
            vec![
                WarnOutcome { user_id: 42, action_id: 11, active_count: 1, should_escalate: false },
                WarnOutcome { user_id: 43, action_id: 12, active_count: 3, should_escalate: true },
            ]
        );
    }

    #[tokio::test]
    async fn warn_batch_rejects_misaligned_targets() {
        let store = FakeWarnStore { recorded: vec![] };
        let preparation = WarnPreparation {
            batch_id: 5,
            chat_id: -100,
            target_user_ids: vec![42],
            actor_user_id: 9,
            ttl: std::time::Duration::from_secs(60),
            reason: None,
        };
        assert!(matches!(
            execute_warn_batch(&store, &preparation, &[43]).await,
            Err(Error::InvalidInput(_))
        ));
        assert!(matches!(
            execute_warn_batch(&store, &preparation, &[42]).await,
            Err(Error::InvalidInput(_))
        ));
    }
    fn undo_snapshot() -> UndoClaimSnapshot {
        UndoClaimSnapshot {
            expired: false,
            already_undone: false,
            status: Some(ActionStatus::Applied),
            action_kind: Some(SanctionKind::Mute),
            was_revoked_by_target_batch: false,
            existing_operation_present: false,
            existing_operation_kind: None,
            existing_operation_status: None,
            inflight: false,
            active_restriction_exists: false,
            is_latest_active: true,
        }
    }

    #[test]
    fn undo_decision_table_matches_legacy_branch_order() {
        // Happy path: applied mute, latest active -> claim.
        assert_eq!(decide_undo_claim(&undo_snapshot()), UndoDecision::RestrictionClaimed);

        // Expiry wins over everything.
        let mut s = undo_snapshot();
        s.expired = true;
        s.already_undone = true;
        assert_eq!(decide_undo_claim(&s), UndoDecision::Expired);

        // Already undone by this actor -> conflict.
        let mut s = undo_snapshot();
        s.already_undone = true;
        assert_eq!(decide_undo_claim(&s), UndoDecision::Conflict);

        // Status gate: failed/unknown/pending/missing -> conflict.
        for status in [
            Some(ActionStatus::Failed),
            Some(ActionStatus::Unknown),
            Some(ActionStatus::Pending),
            Some(ActionStatus::Processing),
            None,
        ] {
            let mut s = undo_snapshot();
            s.status = status;
            assert_eq!(decide_undo_claim(&s), UndoDecision::Conflict, "{status:?}");
        }

        // Revoked restriction not revoked by the target batch -> conflict.
        let mut s = undo_snapshot();
        s.status = Some(ActionStatus::Revoked);
        assert_eq!(decide_undo_claim(&s), UndoDecision::Conflict);

        // Warn branches.
        let mut s = undo_snapshot();
        s.action_kind = Some(SanctionKind::Warn);
        assert_eq!(decide_undo_claim(&s), UndoDecision::WarningRevoked);
        s.status = Some(ActionStatus::Revoked);
        s.was_revoked_by_target_batch = true;
        assert_eq!(decide_undo_claim(&s), UndoDecision::WarningRestored);

        // Existing operation reuse precedes inflight.
        let mut s = undo_snapshot();
        s.existing_operation_present = true;
        s.existing_operation_status = Some(OperationStatus::Pending);
        s.existing_operation_kind = Some(OperationKind::Undo);
        s.inflight = true;
        assert_eq!(decide_undo_claim(&s), UndoDecision::RestrictionClaimed);
        s.existing_operation_kind = Some(OperationKind::Restore);
        assert_eq!(decide_undo_claim(&s), UndoDecision::RestrictionReapplyClaimed);
        s.existing_operation_status = Some(OperationStatus::Processing);
        assert_eq!(decide_undo_claim(&s), UndoDecision::Conflict);

        // Inflight blocks fresh claims.
        let mut s = undo_snapshot();
        s.inflight = true;
        assert_eq!(decide_undo_claim(&s), UndoDecision::Conflict);

        // Revoked restriction: active restriction blocks restore.
        let mut s = undo_snapshot();
        s.status = Some(ActionStatus::Revoked);
        s.was_revoked_by_target_batch = true;
        s.active_restriction_exists = true;
        assert_eq!(decide_undo_claim(&s), UndoDecision::Conflict);
        s.active_restriction_exists = false;
        assert_eq!(decide_undo_claim(&s), UndoDecision::RestrictionReapplyClaimed);

        // Applied but superseded by a newer active restriction.
        let mut s = undo_snapshot();
        s.is_latest_active = false;
        assert_eq!(decide_undo_claim(&s), UndoDecision::Conflict);
    }
    struct FakeUndoStore {
        previous: Option<PreviousAction>,
        start_result: bool,
        fail_on_finish: bool,
        fail_finish_ids: Vec<i64>,
        fail_start_ids: Vec<i64>,
        fail_previous: bool,
        previous_after_start: Option<PreviousAction>,
        use_previous_after_start: bool,
        fail_previous_after_start: bool,
        calls: Arc<Mutex<Vec<String>>>,
    }

    #[async_trait]
    impl UndoStore for FakeUndoStore {
        async fn previous_action(&self, action_id: i64) -> Result<Option<PreviousAction>, Error> {
            let previous_count = {
                let mut calls = self.calls.lock().unwrap();
                calls.push(format!("previous:{action_id}"));
                calls.iter().filter(|call| call.starts_with("previous:")).count()
            };
            if self.fail_previous {
                return Err(Error::Store("store unavailable".to_string()));
            }
            if previous_count > 1 && self.fail_previous_after_start {
                return Err(Error::Store("store unavailable".to_string()));
            }
            if previous_count > 1 && self.use_previous_after_start {
                return Ok(self.previous_after_start.clone());
            }
            Ok(self.previous.clone())
        }

        async fn start_undo(&self, undo_batch_id: i64, action_id: i64) -> Result<bool, Error> {
            self.calls.lock().unwrap().push(format!("start:{undo_batch_id}:{action_id}"));
            if self.fail_start_ids.contains(&action_id) {
                return Err(Error::Store("store unavailable".to_string()));
            }
            Ok(self.start_result)
        }

        async fn finish_undo(
            &self,
            undo_batch_id: i64,
            action_id: i64,
            actor_user_id: i64,
            succeeded: bool,
            unknown: bool,
            reapply: bool,
        ) -> Result<(), Error> {
            self.calls.lock().unwrap().push(format!(
                "finish:{undo_batch_id}:{action_id}:{actor_user_id}:{succeeded}:{unknown}:\
                 {reapply}"
            ));
            if self.fail_on_finish || self.fail_finish_ids.contains(&action_id) {
                return Err(Error::Store("store unavailable".to_string()));
            }
            Ok(())
        }
    }

    struct FakeUndoTelegram {
        restore_outcome: EffectOutcome,
        reapply_outcome: EffectOutcome,
        calls: Arc<Mutex<Vec<String>>>,
    }

    #[async_trait]
    impl TelegramEffectPort for FakeUndoTelegram {
        async fn apply_mute(
            &self,
            _target_user_id: i64,
            _expires_at: Option<DateTime<Utc>>,
        ) -> EffectOutcome {
            EffectOutcome::Rejected
        }

        async fn apply_ban(
            &self,
            _target_user_id: i64,
            _expires_at: Option<DateTime<Utc>>,
        ) -> EffectOutcome {
            EffectOutcome::Rejected
        }

        async fn restore_restriction(
            &self,
            target_user_id: i64,
            current_action: &str,
            previous: Option<&PreviousAction>,
        ) -> EffectOutcome {
            self.calls.lock().unwrap().push(format!(
                "restore:{target_user_id}:{current_action}:{}",
                previous.map_or("-".to_string(), |prev| prev.action.clone())
            ));
            self.restore_outcome
        }

        async fn reapply_restriction(
            &self,
            target_user_id: i64,
            action: &str,
            expires_at: Option<DateTime<Utc>>,
        ) -> EffectOutcome {
            self.calls
                .lock()
                .unwrap()
                .push(format!("reapply:{target_user_id}:{action}:{}", expires_at.is_some()));
            self.reapply_outcome
        }
    }

    fn claimed_undo(reapply: bool) -> ClaimedUndo {
        ClaimedUndo {
            action_id: 11,
            user_id: 42,
            action: "mute".to_string(),
            expires_at: None,
            reapply,
        }
    }

    #[tokio::test]
    async fn undo_restore_fetches_previous_starts_effects_and_finishes() {
        let store_calls = Arc::new(Mutex::new(Vec::new()));
        let telegram_calls = Arc::new(Mutex::new(Vec::new()));
        let store = FakeUndoStore {
            previous: Some(PreviousAction { action: "ban".to_string(), expires_at: None }),
            start_result: true,
            fail_on_finish: false,
            fail_finish_ids: vec![],
            fail_start_ids: vec![],
            fail_previous: false,
            previous_after_start: None,
            use_previous_after_start: false,
            fail_previous_after_start: false,
            calls: store_calls.clone(),
        };
        let telegram = FakeUndoTelegram {
            restore_outcome: EffectOutcome::Applied,
            reapply_outcome: EffectOutcome::Applied,
            calls: telegram_calls.clone(),
        };
        let outcomes =
            execute_undo_claimed(&store, &telegram, 5, 9, &[claimed_undo(false)]).await.unwrap();
        assert_eq!(
            outcomes,
            vec![UndoExecutionOutcome::Restored {
                user_id: 42,
                previous_action: Some("ban".to_string()),
            }]
        );
        assert_eq!(
            *store_calls.lock().unwrap(),
            ["previous:11", "start:5:11", "previous:11", "finish:5:11:9:true:false:false"]
        );
        assert_eq!(*telegram_calls.lock().unwrap(), ["restore:42:mute:ban"]);
    }

    #[tokio::test]
    async fn undo_reapply_skips_previous_lookup() {
        let store_calls = Arc::new(Mutex::new(Vec::new()));
        let store = FakeUndoStore {
            previous: Some(PreviousAction { action: "ban".to_string(), expires_at: None }),
            start_result: true,
            fail_on_finish: false,
            fail_finish_ids: vec![],
            fail_start_ids: vec![],
            fail_previous: false,
            previous_after_start: None,
            use_previous_after_start: false,
            fail_previous_after_start: false,
            calls: store_calls.clone(),
        };
        let telegram = FakeUndoTelegram {
            restore_outcome: EffectOutcome::Unknown,
            reapply_outcome: EffectOutcome::Applied,
            calls: Arc::new(Mutex::new(Vec::new())),
        };
        let outcomes =
            execute_undo_claimed(&store, &telegram, 5, 9, &[claimed_undo(true)]).await.unwrap();
        assert_eq!(
            outcomes,
            vec![UndoExecutionOutcome::Reapplied { user_id: 42, action: "mute".to_string() }]
        );
        assert_eq!(*store_calls.lock().unwrap(), ["start:5:11", "finish:5:11:9:true:false:true"]);
    }

    #[tokio::test]
    async fn undo_start_race_and_finish_flags() {
        let telegram = FakeUndoTelegram {
            restore_outcome: EffectOutcome::Unknown,
            reapply_outcome: EffectOutcome::Rejected,
            calls: Arc::new(Mutex::new(Vec::new())),
        };
        let store = FakeUndoStore {
            previous: None,
            start_result: false,
            fail_on_finish: false,
            fail_finish_ids: vec![],
            fail_start_ids: vec![],
            fail_previous: false,
            previous_after_start: None,
            use_previous_after_start: false,
            fail_previous_after_start: false,
            calls: Arc::new(Mutex::new(Vec::new())),
        };
        let outcomes =
            execute_undo_claimed(&store, &telegram, 5, 9, &[claimed_undo(false)]).await.unwrap();
        assert_eq!(outcomes, vec![UndoExecutionOutcome::AlreadyRunning { user_id: 42 }]);

        let store_calls = Arc::new(Mutex::new(Vec::new()));
        let store = FakeUndoStore {
            previous: None,
            start_result: true,
            fail_on_finish: false,
            fail_finish_ids: vec![],
            fail_start_ids: vec![],
            fail_previous: false,
            previous_after_start: None,
            use_previous_after_start: false,
            fail_previous_after_start: false,
            calls: store_calls.clone(),
        };
        let outcomes =
            execute_undo_claimed(&store, &telegram, 5, 9, &[claimed_undo(false)]).await.unwrap();
        assert_eq!(outcomes, vec![UndoExecutionOutcome::Unknown { user_id: 42, reapply: false }]);
        assert_eq!(
            *store_calls.lock().unwrap(),
            ["previous:11", "start:5:11", "previous:11", "finish:5:11:9:false:true:false"]
        );

        let store = FakeUndoStore {
            previous: None,
            start_result: true,
            fail_on_finish: true,
            fail_finish_ids: vec![],
            fail_start_ids: vec![],
            fail_previous: false,
            previous_after_start: None,
            use_previous_after_start: false,
            fail_previous_after_start: false,
            calls: Arc::new(Mutex::new(Vec::new())),
        };
        // B8-D22: finish failure records the classified outcome
        // (Unknown here) instead of aborting the batch with Err.
        let outcomes =
            execute_undo_claimed(&store, &telegram, 5, 9, &[claimed_undo(false)]).await.unwrap();
        assert_eq!(outcomes, vec![UndoExecutionOutcome::Unknown { user_id: 42, reapply: false }]);
    }
    #[test]
    fn undo_decision_invariants_over_full_snapshot_space() {
        // Exhaustive enumeration: every snapshot combination must
        // satisfy necessary-condition invariants derived from the
        // legacy branch precedence (exact characterization lives in
        // undo_decision_table_matches_legacy_branch_order).
        let statuses = [
            None,
            Some(ActionStatus::Pending),
            Some(ActionStatus::Processing),
            Some(ActionStatus::Applied),
            Some(ActionStatus::Failed),
            Some(ActionStatus::Unknown),
            Some(ActionStatus::Revoked),
            Some(ActionStatus::Superseded),
            Some(ActionStatus::Expired),
        ];
        let kinds = [
            None,
            Some(SanctionKind::Mute),
            Some(SanctionKind::Ban),
            Some(SanctionKind::Warn),
            Some(SanctionKind::AutoMute),
        ];
        let op_kinds = [
            (false, None, None),
            (true, Some(OperationKind::Undo), Some(OperationStatus::Pending)),
            (true, Some(OperationKind::Restore), Some(OperationStatus::Pending)),
            (true, Some(OperationKind::Undo), Some(OperationStatus::Processing)),
            (true, None, None),
        ];
        let mut checked = 0_usize;
        for &status in &statuses {
            for &kind in &kinds {
                for bits in 0_u32..64 {
                    let snap = UndoClaimSnapshot {
                        expired: bits & 1 != 0,
                        already_undone: bits & 2 != 0,
                        was_revoked_by_target_batch: bits & 4 != 0,
                        inflight: bits & 8 != 0,
                        active_restriction_exists: bits & 16 != 0,
                        is_latest_active: bits & 32 != 0,
                        status,
                        action_kind: kind,
                        existing_operation_present: false,
                        existing_operation_kind: None,
                        existing_operation_status: None,
                    };
                    for &(present, op_kind, op_status) in &op_kinds {
                        let s = UndoClaimSnapshot {
                            existing_operation_present: present,
                            existing_operation_kind: op_kind,
                            existing_operation_status: op_status,
                            ..snap.clone()
                        };
                        let d = decide_undo_claim(&s);
                        checked += 1;
                        if s.expired {
                            assert_eq!(d, UndoDecision::Expired, "{s:?}");
                            continue;
                        }
                        if s.already_undone {
                            assert_eq!(d, UndoDecision::Conflict, "{s:?}");
                            continue;
                        }
                        match d {
                            UndoDecision::WarningRestored => {
                                assert_eq!(s.status, Some(ActionStatus::Revoked), "{s:?}");
                                assert_eq!(s.action_kind, Some(SanctionKind::Warn), "{s:?}");
                                assert!(s.was_revoked_by_target_batch, "{s:?}");
                            }
                            UndoDecision::WarningRevoked => {
                                assert_eq!(s.action_kind, Some(SanctionKind::Warn), "{s:?}");
                                assert_eq!(s.status, Some(ActionStatus::Applied), "{s:?}");
                            }
                            UndoDecision::RestrictionReapplyClaimed => {
                                let via_existing = s.existing_operation_present
                                    && s.existing_operation_status
                                        == Some(OperationStatus::Pending)
                                    && s.existing_operation_kind == Some(OperationKind::Restore);
                                let via_revoked = s.status == Some(ActionStatus::Revoked)
                                    && !s.active_restriction_exists
                                    && !s.existing_operation_present;
                                assert!(via_existing || via_revoked, "{s:?}");
                            }
                            UndoDecision::RestrictionClaimed => {
                                let via_existing = s.existing_operation_present
                                    && s.existing_operation_status
                                        == Some(OperationStatus::Pending)
                                    && s.existing_operation_kind != Some(OperationKind::Restore);
                                let fresh = !s.existing_operation_present
                                    && !s.inflight
                                    && s.is_latest_active;
                                assert!(via_existing || fresh, "{s:?}");
                            }
                            UndoDecision::Expired | UndoDecision::Conflict => {}
                        }
                        if s.status != Some(ActionStatus::Applied)
                            && !(s.status == Some(ActionStatus::Revoked)
                                && s.was_revoked_by_target_batch)
                        {
                            assert_eq!(d, UndoDecision::Conflict, "gate {s:?}");
                        }
                    }
                }
            }
        }
        assert_eq!(checked, 9 * 5 * 64 * 5);
    }

    #[tokio::test]
    async fn restriction_redelivery_after_apply_performs_no_second_effect() {
        struct SwitchStore {
            applied: std::sync::atomic::AtomicBool,
        }
        #[async_trait]
        impl ModerationStore for SwitchStore {
            async fn prepare_batch(
                &self,
                _preparations: &[Preparation],
            ) -> Result<Vec<Option<PreparedAction>>, Error> {
                let status = if self.applied.load(std::sync::atomic::Ordering::SeqCst) {
                    "applied"
                } else {
                    "pending"
                };
                Ok(vec![Some(PreparedAction {
                    id: 11,
                    status: status.to_string(),
                    expires_at: None,
                })])
            }
            async fn start_prepared(&self, _id: i64) -> Result<bool, Error> {
                Ok(true)
            }
            async fn mark_succeeded(&self, _id: i64) -> Result<(), Error> {
                self.applied.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(())
            }
            async fn mark_failed(
                &self,
                _id: i64,
                _outcome: EffectOutcome,
                _details: &'static str,
            ) -> Result<(), Error> {
                Ok(())
            }
        }
        let telegram_calls = Arc::new(Mutex::new(Vec::new()));
        let telegram =
            FakeTelegram { outcome: EffectOutcome::Applied, calls: telegram_calls.clone() };
        let store = SwitchStore { applied: std::sync::atomic::AtomicBool::new(false) };
        let preparations = vec![Preparation {
            batch_id: 1,
            chat_id: -100,
            target_user_id: 42,
            actor_user_id: 9,
            action: "mute".to_string(),
            reason: None,
            expires_at: None,
            automatic: false,
        }];
        let first =
            execute_restriction_batch(&store, &telegram, &preparations, &[42], SanctionKind::Mute)
                .await
                .unwrap();
        assert_eq!(first, vec![TargetOutcome::Applied { user_id: 42, expires_at: None }]);
        // Redelivery of the same batch: store now reports applied,
        // executor must not touch Telegram again.
        let second =
            execute_restriction_batch(&store, &telegram, &preparations, &[42], SanctionKind::Mute)
                .await
                .unwrap();
        assert_eq!(second, vec![TargetOutcome::AlreadyApplied { user_id: 42, expires_at: None }]);
        assert_eq!(telegram_calls.lock().unwrap().len(), 1);
    }

    // ---- Audit B8-D22/B8-D23 reproducers (current behaviour pins) ----

    #[tokio::test]
    async fn revoke_finish_error_records_unrecorded_and_continues() {
        let store_calls = Arc::new(Mutex::new(Vec::new()));
        let telegram_calls = Arc::new(Mutex::new(Vec::new()));
        let store = FakeRevokeStore {
            claimed: vec![
                prepared_revoke("pending"),
                Some(PreparedRevoke {
                    operation_id: 22,
                    action_id: 12,
                    action: "mute".to_string(),
                    operation_status: "pending".to_string(),
                }),
            ],
            start_result: true,
            fail_on_finish: false,
            fail_finish_ids: vec![11],
            fail_start_ids: vec![],
            calls: store_calls.clone(),
        };
        let telegram = FakeRevokeTelegram {
            clear_outcome: EffectOutcome::Applied,
            calls: telegram_calls.clone(),
        };
        let mut preparation = revoke_preparation();
        preparation.target_user_ids = vec![42, 43];
        let result = execute_revoke_batch(&store, &telegram, &preparation, &[42, 43], None).await;
        // B8-D22 fixed: finish failure on target 42 records
        // RevokedUnrecorded and the batch continues to target 43.
        assert_eq!(
            result.unwrap(),
            vec![
                RevokeOutcome::RevokedUnrecorded { user_id: 42 },
                RevokeOutcome::Revoked { user_id: 43 },
            ]
        );
        assert_eq!(*telegram_calls.lock().unwrap(), ["clear:42:mute", "clear:43:mute"]);
    }

    #[tokio::test]
    async fn restriction_start_error_records_not_started_and_continues() {
        let store_calls = Arc::new(Mutex::new(Vec::new()));
        let telegram_calls = Arc::new(Mutex::new(Vec::new()));
        let store = FakeStore {
            prepared: vec![prepared(11, "pending"), prepared(12, "pending")],
            start_result: true,
            fail_on_succeed: false,
            fail_on_mark_failed: false,
            fail_start_ids: vec![11],
            calls: store_calls.clone(),
        };
        let telegram =
            FakeTelegram { outcome: EffectOutcome::Applied, calls: telegram_calls.clone() };
        let result = execute_restriction_batch(
            &store,
            &telegram,
            &preparations(&[42, 43]),
            &[42, 43],
            SanctionKind::Mute,
        )
        .await;
        // B8-D22 fixed: start failure on target 42 records NotStarted
        // (no effect attempted for it) and target 43 still applies.
        assert_eq!(
            result.unwrap(),
            vec![
                TargetOutcome::NotStarted { user_id: 42 },
                TargetOutcome::Applied { user_id: 43, expires_at: None },
            ]
        );
        assert_eq!(*telegram_calls.lock().unwrap(), ["mute:43:false"]);
        assert_eq!(*store_calls.lock().unwrap(), ["prepare", "start:11", "start:12", "succeed:12"]);
    }

    #[tokio::test]
    async fn undo_finish_error_records_unrecorded_and_continues() {
        let telegram_calls = Arc::new(Mutex::new(Vec::new()));
        let store = FakeUndoStore {
            previous: None,
            start_result: true,
            fail_on_finish: false,
            fail_finish_ids: vec![11],
            fail_start_ids: vec![],
            fail_previous: false,
            previous_after_start: None,
            use_previous_after_start: false,
            fail_previous_after_start: false,
            calls: Arc::new(Mutex::new(Vec::new())),
        };
        let telegram = FakeUndoTelegram {
            restore_outcome: EffectOutcome::Applied,
            reapply_outcome: EffectOutcome::Applied,
            calls: telegram_calls.clone(),
        };
        let mut second = claimed_undo(false);
        second.action_id = 12;
        second.user_id = 43;
        let result =
            execute_undo_claimed(&store, &telegram, 5, 9, &[claimed_undo(false), second]).await;
        // B8-D22 fixed: finish failure on claim 42 records
        // AppliedUnrecorded and the batch continues to claim 43.
        assert_eq!(
            result.unwrap(),
            vec![
                UndoExecutionOutcome::AppliedUnrecorded { user_id: 42, reapply: false },
                UndoExecutionOutcome::Restored { user_id: 43, previous_action: None },
            ]
        );
        assert_eq!(*telegram_calls.lock().unwrap(), ["restore:42:mute:-", "restore:43:mute:-"]);
    }

    #[tokio::test]
    async fn cancellation_strands_processing_until_reconciled() {
        // B8-D23 characterization: dropping the executor future after
        // start_prepared but before the effect records no terminal
        // transition; the row stays Processing and redelivery surfaces
        // Uncertain (never a blind re-apply, never back to Pending).
        struct PendingTelegram {
            calls: Arc<Mutex<Vec<String>>>,
        }

        #[async_trait]
        impl TelegramEffectPort for PendingTelegram {
            async fn apply_mute(
                &self,
                target_user_id: i64,
                _expires_at: Option<DateTime<Utc>>,
            ) -> EffectOutcome {
                self.calls.lock().unwrap().push(format!("mute:{target_user_id}"));
                std::future::pending::<EffectOutcome>().await
            }

            async fn apply_ban(
                &self,
                _target_user_id: i64,
                _expires_at: Option<DateTime<Utc>>,
            ) -> EffectOutcome {
                std::future::pending::<EffectOutcome>().await
            }
        }

        struct NoopWake;

        impl std::task::Wake for NoopWake {
            fn wake(self: Arc<Self>) {}
        }

        let store_calls = Arc::new(Mutex::new(Vec::new()));
        let store = FakeStore {
            prepared: vec![prepared(11, "pending")],
            start_result: true,
            fail_on_succeed: false,
            fail_on_mark_failed: false,
            fail_start_ids: vec![],
            calls: store_calls.clone(),
        };
        let telegram = PendingTelegram { calls: Arc::new(Mutex::new(Vec::new())) };
        let prep = preparations(&[42]);
        let mut fut = Box::pin(execute_restriction_batch(
            &store,
            &telegram,
            &prep,
            &[42],
            SanctionKind::Mute,
        ));
        let waker = std::task::Waker::from(Arc::new(NoopWake));
        let mut cx = std::task::Context::from_waker(&waker);
        assert!(std::future::Future::poll(fut.as_mut(), &mut cx).is_pending());
        drop(fut);
        // Stranded in Processing: start recorded, no terminal mark.
        assert_eq!(*store_calls.lock().unwrap(), ["prepare", "start:11"]);

        // Redelivery: Processing surfaces as Uncertain, effect not repeated.
        let redelivered = FakeStore {
            prepared: vec![prepared(11, "processing")],
            start_result: true,
            fail_on_succeed: false,
            fail_on_mark_failed: false,
            fail_start_ids: vec![],
            calls: Arc::new(Mutex::new(Vec::new())),
        };
        let telegram_calls = Arc::new(Mutex::new(Vec::new()));
        let telegram2 =
            FakeTelegram { outcome: EffectOutcome::Applied, calls: telegram_calls.clone() };
        let outcomes = execute_restriction_batch(
            &redelivered,
            &telegram2,
            &preparations(&[42]),
            &[42],
            SanctionKind::Mute,
        )
        .await
        .unwrap();
        assert_eq!(outcomes, vec![TargetOutcome::Uncertain { user_id: 42 }]);
        assert!(telegram_calls.lock().unwrap().is_empty());
    }

    // ---- B8-D22 branch coverage for start/previous store errors ----

    #[tokio::test]
    async fn revoke_start_error_records_not_started_and_continues() {
        let telegram_calls = Arc::new(Mutex::new(Vec::new()));
        let store = FakeRevokeStore {
            claimed: vec![
                prepared_revoke("pending"),
                Some(PreparedRevoke {
                    operation_id: 22,
                    action_id: 12,
                    action: "mute".to_string(),
                    operation_status: "pending".to_string(),
                }),
            ],
            start_result: true,
            fail_on_finish: false,
            fail_finish_ids: vec![],
            fail_start_ids: vec![21],
            calls: Arc::new(Mutex::new(Vec::new())),
        };
        let telegram = FakeRevokeTelegram {
            clear_outcome: EffectOutcome::Applied,
            calls: telegram_calls.clone(),
        };
        let mut preparation = revoke_preparation();
        preparation.target_user_ids = vec![42, 43];
        let outcomes =
            execute_revoke_batch(&store, &telegram, &preparation, &[42, 43], None).await.unwrap();
        assert_eq!(
            outcomes,
            vec![RevokeOutcome::NotStarted { user_id: 42 }, RevokeOutcome::Revoked { user_id: 43 }]
        );
        assert_eq!(*telegram_calls.lock().unwrap(), ["clear:43:mute"]);
    }

    #[tokio::test]
    async fn undo_previous_error_records_not_started_and_continues() {
        let telegram_calls = Arc::new(Mutex::new(Vec::new()));
        let store = FakeUndoStore {
            previous: None,
            start_result: true,
            fail_on_finish: false,
            fail_finish_ids: vec![],
            fail_start_ids: vec![],
            fail_previous: true,
            previous_after_start: None,
            use_previous_after_start: false,
            fail_previous_after_start: false,
            calls: Arc::new(Mutex::new(Vec::new())),
        };
        let telegram = FakeUndoTelegram {
            restore_outcome: EffectOutcome::Applied,
            reapply_outcome: EffectOutcome::Applied,
            calls: telegram_calls.clone(),
        };
        // Claim 42 (restore) fails the previous-action lookup; claim 43
        // (reapply) skips the lookup and still runs.
        let mut second = claimed_undo(true);
        second.action_id = 12;
        second.user_id = 43;
        let outcomes =
            execute_undo_claimed(&store, &telegram, 5, 9, &[claimed_undo(false), second])
                .await
                .unwrap();
        assert_eq!(
            outcomes,
            vec![
                UndoExecutionOutcome::NotStarted { user_id: 42 },
                UndoExecutionOutcome::Reapplied { user_id: 43, action: "mute".to_string() },
            ]
        );
        assert_eq!(*telegram_calls.lock().unwrap(), ["reapply:43:mute:false"]);
    }

    #[tokio::test]
    async fn undo_start_error_records_not_started_and_continues() {
        let telegram_calls = Arc::new(Mutex::new(Vec::new()));
        let store = FakeUndoStore {
            previous: None,
            start_result: true,
            fail_on_finish: false,
            fail_finish_ids: vec![],
            fail_start_ids: vec![11],
            fail_previous: false,
            previous_after_start: None,
            use_previous_after_start: false,
            fail_previous_after_start: false,
            calls: Arc::new(Mutex::new(Vec::new())),
        };
        let telegram = FakeUndoTelegram {
            restore_outcome: EffectOutcome::Applied,
            reapply_outcome: EffectOutcome::Applied,
            calls: telegram_calls.clone(),
        };
        let mut second = claimed_undo(false);
        second.action_id = 12;
        second.user_id = 43;
        let outcomes =
            execute_undo_claimed(&store, &telegram, 5, 9, &[claimed_undo(false), second])
                .await
                .unwrap();
        assert_eq!(
            outcomes,
            vec![
                UndoExecutionOutcome::NotStarted { user_id: 42 },
                UndoExecutionOutcome::Restored { user_id: 43, previous_action: None },
            ]
        );
        assert_eq!(*telegram_calls.lock().unwrap(), ["restore:43:mute:-"]);
    }

    #[tokio::test]
    async fn undo_restore_uses_snapshot_refetched_under_claim() {
        // Hunt (moderation contract candidate 3): the pre-start probe
        // snapshot must not be the one the effect consumes. The store
        // flips the predecessor between probe and claim; the restore
        // must use the snapshot re-fetched under the started claim.
        let store_calls = Arc::new(Mutex::new(Vec::new()));
        let telegram_calls = Arc::new(Mutex::new(Vec::new()));
        let store = FakeUndoStore {
            previous: Some(PreviousAction { action: "warn".to_string(), expires_at: None }),
            start_result: true,
            fail_on_finish: false,
            fail_finish_ids: vec![],
            fail_start_ids: vec![],
            fail_previous: false,
            previous_after_start: Some(PreviousAction {
                action: "ban".to_string(),
                expires_at: None,
            }),
            use_previous_after_start: true,
            fail_previous_after_start: false,
            calls: store_calls.clone(),
        };
        let telegram = FakeUndoTelegram {
            restore_outcome: EffectOutcome::Applied,
            reapply_outcome: EffectOutcome::Applied,
            calls: telegram_calls.clone(),
        };
        let outcomes =
            execute_undo_claimed(&store, &telegram, 5, 9, &[claimed_undo(false)]).await.unwrap();
        assert_eq!(
            outcomes,
            vec![UndoExecutionOutcome::Restored {
                user_id: 42,
                previous_action: Some("ban".to_string()),
            }]
        );
        assert_eq!(*telegram_calls.lock().unwrap(), ["restore:42:mute:ban"]);
        assert_eq!(
            *store_calls.lock().unwrap(),
            ["previous:11", "start:5:11", "previous:11", "finish:5:11:9:true:false:false"]
        );
    }

    #[tokio::test]
    async fn undo_refetch_failure_finishes_unknown_without_effect() {
        // The under-claim re-fetch fails after start succeeded: no
        // Telegram effect may be attempted with the stale probe
        // snapshot; the claimed operation is finished as unknown.
        let store_calls = Arc::new(Mutex::new(Vec::new()));
        let telegram_calls = Arc::new(Mutex::new(Vec::new()));
        let store = FakeUndoStore {
            previous: Some(PreviousAction { action: "warn".to_string(), expires_at: None }),
            start_result: true,
            fail_on_finish: false,
            fail_finish_ids: vec![],
            fail_start_ids: vec![],
            fail_previous: false,
            previous_after_start: None,
            use_previous_after_start: false,
            fail_previous_after_start: true,
            calls: store_calls.clone(),
        };
        let telegram = FakeUndoTelegram {
            restore_outcome: EffectOutcome::Applied,
            reapply_outcome: EffectOutcome::Applied,
            calls: telegram_calls.clone(),
        };
        let outcomes =
            execute_undo_claimed(&store, &telegram, 5, 9, &[claimed_undo(false)]).await.unwrap();
        assert_eq!(outcomes, vec![UndoExecutionOutcome::Unknown { user_id: 42, reapply: false }]);
        assert!(
            telegram_calls.lock().unwrap().is_empty(),
            "no effect may run on the stale probe snapshot"
        );
        assert_eq!(
            *store_calls.lock().unwrap(),
            ["previous:11", "start:5:11", "previous:11", "finish:5:11:9:false:true:false"]
        );
    }

    /// Idempotent-by-batch-id warn store (the documented contract):
    /// first call commits and loses the response; redelivery of the
    /// same preparation returns the recorded results without
    /// recording again.
    type CommittedWarnBatch = Option<(i64, Vec<RecordedWarning>)>;

    struct DedupWarnStore {
        committed: Arc<Mutex<CommittedWarnBatch>>,
        commits: Arc<Mutex<usize>>,
        lose_first_response: Arc<std::sync::atomic::AtomicBool>,
    }

    #[async_trait]
    impl WarnStore for DedupWarnStore {
        async fn add_warnings(
            &self,
            preparation: &WarnPreparation,
        ) -> Result<Vec<RecordedWarning>, Error> {
            let mut guard = self.committed.lock().unwrap();
            if let Some((batch_id, recorded)) = guard.as_ref() {
                assert_eq!(*batch_id, preparation.batch_id);
                return Ok(recorded.clone());
            }
            let recorded: Vec<RecordedWarning> = preparation
                .target_user_ids
                .iter()
                .enumerate()
                .map(|(index, _)| RecordedWarning {
                    action_id: 11 + index as i64,
                    active_count: 1,
                    should_escalate: false,
                })
                .collect();
            *self.commits.lock().unwrap() += 1;
            *guard = Some((preparation.batch_id, recorded.clone()));
            drop(guard);
            if self.lose_first_response.swap(false, std::sync::atomic::Ordering::Relaxed) {
                return Err(Error::Store("response lost after commit".to_string()));
            }
            Ok(recorded)
        }
    }

    #[tokio::test]
    async fn warn_batch_redelivery_after_lost_response_records_once() {
        let store = DedupWarnStore {
            committed: Arc::new(Mutex::new(None)),
            commits: Arc::new(Mutex::new(0)),
            lose_first_response: Arc::new(std::sync::atomic::AtomicBool::new(true)),
        };
        let preparation = WarnPreparation {
            batch_id: 7,
            chat_id: -100,
            target_user_ids: vec![42, 43],
            actor_user_id: 9,
            ttl: std::time::Duration::from_secs(60),
            reason: None,
        };
        // First delivery commits but the response is lost.
        assert!(execute_warn_batch(&store, &preparation, &[42, 43]).await.is_err());
        // Redelivery of the same preparation returns the same recorded
        // warnings; nothing is recorded twice.
        let outcomes = execute_warn_batch(&store, &preparation, &[42, 43]).await.unwrap();
        assert_eq!(
            outcomes,
            vec![
                WarnOutcome { user_id: 42, action_id: 11, active_count: 1, should_escalate: false },
                WarnOutcome { user_id: 43, action_id: 12, active_count: 1, should_escalate: false },
            ]
        );
        assert_eq!(*store.commits.lock().unwrap(), 1);
    }
}
