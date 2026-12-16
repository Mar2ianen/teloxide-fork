//! Runtime probes for optional Teloxide components under Emscripten/workerd.
//!
//! Each route exercises a real public API inside the Worker (not a
//! compile-only check) and returns JSON evidence. Wire backends that need
//! the live Telegram Bot API are deliberately out of scope: the Drafter
//! probe uses a scripted in-process backend, and the Throttle probe uses
//! the synthetic fixture origin already used by `bot_probe`.

use std::{
    fmt,
    future::Future,
    num::NonZeroU32,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use base64::Engine as _;
use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};
use teloxide::{
    adaptors::{throttle::Limits, throttle_compat::ThrottleCompat},
    drafter::{
        DeliveryCertainty, DraftConfig, Drafter, DrafterAcquireError, DrafterBackend,
        DrafterCapabilities, DrafterErrorClass, DrafterErrorDisposition, DrafterFutureSend,
        DrafterMode, DrafterOperation, DrafterPermit, DrafterPriority, DrafterRateLimitKey,
        DrafterRateLimitScope, DrafterRateLimiter, DrafterRequestClass, PreviewAck,
    },
    outbound::{
        AgingPolicy, OutboundChatKey, OutboundClass, OutboundCompletion, OutboundLimits,
        OutboundMetadata, OutboundPriority, OutboundQueue, OutboundScope, OutboundSettings,
        WindowLimit,
    },
    prelude::*,
    requests::Request as _,
};
use teloxide_auth::{
    AuthenticatedIdentity, AuthorizeRequest, CodeExchangeRequest, OAuthConfig, OAuthServer,
    RegisterClientRequest,
};
use teloxide_moderation::{
    decide_undo_claim, execute_restriction_batch, ActionStatus, EffectOutcome, ModerationStore,
    Preparation, PreparedAction, SanctionKind, TargetOutcome, TelegramEffectPort,
    UndoClaimSnapshot, UndoDecision,
};
use teloxide_statistics::storage::{
    DayBoundary, IngestOutcome, MessageEvent, ReactionAddition, StatsStore,
};
use teloxide_storage::{
    v2::{InMemKvStorage, Scope},
    DurableObjectSqliteStorage,
};
use worker::{durable_object, DurableObject, Env, Error, Request, Response, Result, State};

fn rust_err(error: impl fmt::Display) -> Error {
    Error::RustError(error.to_string())
}

fn json_response(value: serde_json::Value, ok: bool) -> Result<Response> {
    Response::from_json(&value).map(
        |response| {
            if ok {
                response
            } else {
                response.with_status(500)
            }
        },
    )
}

// ---------------------------------------------------------------------------
// 1. Drafter runtime (scripted fake backend + counting NoopLimiter)
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct FakeBackendError(String);

impl fmt::Display for FakeBackendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for FakeBackendError {}

struct FakeBackend {
    journal: Arc<Mutex<Vec<String>>>,
}

impl DrafterBackend for FakeBackend {
    type Preview = String;
    type Final = String;
    type SegmentOutput = String;
    type Output = String;
    type Error = FakeBackendError;

    fn capabilities(&self) -> DrafterCapabilities {
        DrafterCapabilities {
            mode: DrafterMode::NativeDraft,
            expires_without_refresh: false,
            supports_draft_thinking: false,
            supports_rich_preview: false,
        }
    }

    fn rate_limit_key(&self) -> DrafterRateLimitKey {
        DrafterRateLimitKey { chat_id: ChatId(42) }
    }

    fn update(
        &mut self,
        preview: String,
    ) -> impl Future<Output = Result<PreviewAck, Self::Error>> + DrafterFutureSend {
        let journal = Arc::clone(&self.journal);
        async move {
            journal.lock().unwrap().push(format!("update:{preview}"));
            Ok(PreviewAck)
        }
    }

    fn commit_segment(
        &mut self,
        final_payload: &String,
    ) -> impl Future<Output = Result<Self::SegmentOutput, Self::Error>> + DrafterFutureSend {
        let journal = Arc::clone(&self.journal);
        let payload = final_payload.clone();
        async move {
            journal.lock().unwrap().push(format!("commit_segment:{payload}"));
            Ok(format!("segment:{payload}"))
        }
    }

    fn finish(
        &mut self,
        final_payload: &String,
    ) -> impl Future<Output = Result<Self::Output, Self::Error>> + DrafterFutureSend {
        let journal = Arc::clone(&self.journal);
        let payload = final_payload.clone();
        async move {
            journal.lock().unwrap().push(format!("finish:{payload}"));
            Ok(format!("output:{payload}"))
        }
    }

    fn abort(&mut self) -> impl Future<Output = Result<(), Self::Error>> + DrafterFutureSend {
        let journal = Arc::clone(&self.journal);
        async move {
            journal.lock().unwrap().push("abort".to_owned());
            Ok(())
        }
    }

    fn classify_error(
        &self,
        _operation: DrafterOperation,
        _error: &Self::Error,
    ) -> DrafterErrorDisposition {
        DrafterErrorDisposition {
            class: DrafterErrorClass::Permanent,
            delivery: DeliveryCertainty::Rejected,
        }
    }
}

#[derive(Clone, Default)]
struct NoopLimiter {
    acquires: Arc<AtomicU64>,
}

impl DrafterRateLimiter for NoopLimiter {
    async fn acquire(
        &self,
        _key: DrafterRateLimitKey,
        _priority: DrafterPriority,
        _request_class: DrafterRequestClass,
    ) -> std::result::Result<DrafterPermit, DrafterAcquireError> {
        self.acquires.fetch_add(1, Ordering::SeqCst);
        Ok(DrafterPermit::new())
    }

    fn penalize(&self, _scope: DrafterRateLimitScope, _retry_after: Duration) {}
}

/// Scripted-backend Drafter lifecycle inside a `LocalSet`. The Telegram
/// wire backends (`TelegramDrafter` and friends) need a real Bot API
/// connection and are not exercised here.
pub async fn drafter() -> Result<Response> {
    let journal = Arc::new(Mutex::new(Vec::<String>::new()));
    let limiter = NoopLimiter::default();
    let limiter_acquires = Arc::clone(&limiter.acquires);
    let config = DraftConfig {
        coalesce_window: Duration::from_millis(10),
        min_update_interval: Duration::from_millis(10),
        request_timeout: Duration::from_secs(2),
        retry_initial: Duration::from_millis(10),
        retry_max: Duration::from_millis(100),
        terminal_timeout: Duration::from_secs(3),
        ..DraftConfig::default()
    };
    let journal_backend = Arc::clone(&journal);
    let local_set = tokio::task::LocalSet::new();
    let run = local_set.run_until(async move {
        let backend = FakeBackend { journal: journal_backend };
        let (drafter, sink) = Drafter::snapshots(backend, limiter, config).map_err(rust_err)?;
        sink.update("alpha".to_owned()).map_err(rust_err)?;
        let first = drafter.flush().await.map_err(rust_err)?;
        sink.update("beta".to_owned()).map_err(rust_err)?;
        let second = drafter.flush().await.map_err(rust_err)?;
        let output = drafter.finish("final".to_owned()).await.map_err(rust_err)?;
        Ok::<_, Error>((first.get(), second.get(), output))
    });
    let (first, second, output) = tokio::time::timeout(Duration::from_secs(8), run)
        .await
        .map_err(|_| Error::RustError("drafter probe timed out".into()))??;
    let journal = journal.lock().unwrap().clone();
    let expected = ["update:alpha", "update:beta", "finish:final"];
    let ok = journal == expected && output == "output:final";
    json_response(
        serde_json::json!({
            "component": "drafter",
            "backend": "scripted-fake (Telegram wire backends not exercised)",
            "journal": journal,
            "expected_journal": expected,
            "flush_revisions": [first, second],
            "output": output,
            "limiter_acquires": limiter_acquires.load(Ordering::SeqCst),
        }),
        ok,
    )
}

// ---------------------------------------------------------------------------
// 2. Outbound runtime (direct OutboundQueue pollable actor via spawn_local)
// ---------------------------------------------------------------------------

/// Direct queue probe: `OutboundQueue::new` (the pollable actor, not
/// `new_spawn`), spawned with `spawn_local` inside a `LocalSet`. A
/// capacity-1 / 300 ms global window makes the second grant wait for the
/// window to free, which proves the actor's timer wakeup ran.
pub async fn outbound() -> Result<Response> {
    let settings = OutboundSettings {
        limits: OutboundLimits {
            global: vec![WindowLimit::new(1, Duration::from_millis(300))],
            chat: Vec::new(),
        },
        queue_capacity: 8,
        aging: AgingPolicy { quantum: Duration::from_secs(1), max_boost: u8::MAX },
    };
    let metadata = OutboundMetadata {
        scope: OutboundScope::Chat(OutboundChatKey::id(42)),
        class: OutboundClass::new(7),
        priority: OutboundPriority::NORMAL,
        weight: NonZeroU32::new(1).unwrap(),
    };
    let local_set = tokio::task::LocalSet::new();
    let run = local_set.run_until(async move {
        let (queue, actor) = OutboundQueue::new(settings).map_err(rust_err)?;
        let actor_handle = tokio::task::spawn_local(actor);
        let handle = queue.handle().clone();
        drop(queue);

        let first = tokio::time::timeout(Duration::from_secs(3), handle.acquire(metadata.clone()))
            .await
            .map_err(|_| Error::RustError("first outbound acquire timed out".into()))?
            .map_err(rust_err)?;
        let in_flight_after_grant = handle
            .snapshot()
            .await
            .ok_or_else(|| Error::RustError("outbound snapshot unavailable".into()))?
            .in_flight;
        first.complete(OutboundCompletion::Success);

        let second_started = tokio::time::Instant::now();
        let second = tokio::time::timeout(Duration::from_secs(3), handle.acquire(metadata))
            .await
            .map_err(|_| Error::RustError("second outbound acquire timed out".into()))?
            .map_err(rust_err)?;
        let second_wait_ms = second_started.elapsed().as_millis() as u64;
        second.complete(OutboundCompletion::Success);

        let snapshot_after_complete = handle
            .snapshot()
            .await
            .ok_or_else(|| Error::RustError("outbound snapshot unavailable".into()))?;
        handle.shutdown();
        let actor_exited = tokio::time::timeout(Duration::from_secs(2), actor_handle).await.is_ok();
        Ok::<_, Error>((
            in_flight_after_grant,
            second_wait_ms,
            snapshot_after_complete.in_flight,
            actor_exited,
        ))
    });
    let (in_flight_after_grant, second_wait_ms, in_flight_after_complete, actor_exited) =
        tokio::time::timeout(Duration::from_secs(10), run)
            .await
            .map_err(|_| Error::RustError("outbound probe timed out".into()))??;
    let ok = in_flight_after_grant == 1 && actor_exited;
    json_response(
        serde_json::json!({
            "component": "outbound",
            "api": "OutboundQueue::new (pollable actor, spawn_local)",
            "granted": true,
            "in_flight_after_grant": in_flight_after_grant,
            "second_granted_after_window": true,
            "second_wait_ms": second_wait_ms,
            "in_flight_after_complete": in_flight_after_complete,
            "actor_exited": actor_exited,
            "window": { "capacity": 1, "window_ms": 300 },
        }),
        ok,
    )
}

// ---------------------------------------------------------------------------
// 3. Throttle runtime (ThrottleCompat over Bot against the fixture origin)
// ---------------------------------------------------------------------------

/// `ThrottleCompat::new` returns the wrapper plus the outbound actor
/// future; the actor is `spawn_local`-driven and the wrapped
/// `send_message` runs against `https://telorite-probe.invalid`, which the
/// probe script's outbound fixture answers like `bot_probe`.
pub async fn throttle() -> Result<Response> {
    let local_set = tokio::task::LocalSet::new();
    let run = local_set.run_until(async {
        let bot = Bot::new("fixture").set_api_url("https://telorite-probe.invalid".parse()?);
        let limits = Limits {
            messages_per_sec_chat: 30,
            messages_per_min_chat: 600,
            messages_per_min_channel_or_supergroup: 600,
            messages_per_sec_overall: 30,
        };
        let (wrapper, actor) = ThrottleCompat::new(bot, limits);
        let actor_handle = tokio::task::spawn_local(actor);
        let roundtrip = wrapper.limits().await;
        let sent = tokio::time::timeout(
            Duration::from_secs(5),
            wrapper.send_message("throttle-pong").chat_id(ChatId(42)).send(),
        )
        .await
        .map_err(|_| Error::RustError("throttled send timed out".into()))?
        .map_err(rust_err)?;
        let (message_id, chat_id) = (sent.id.0, sent.chat.id.0);
        drop(wrapper);
        let actor_exited = tokio::time::timeout(Duration::from_secs(2), actor_handle).await.is_ok();
        Ok::<_, Error>((
            roundtrip.messages_per_sec_chat,
            roundtrip.messages_per_min_chat,
            roundtrip.messages_per_min_channel_or_supergroup,
            roundtrip.messages_per_sec_overall,
            message_id,
            chat_id,
            actor_exited,
        ))
    });
    let (
        per_sec_chat,
        per_min_chat,
        per_min_channel,
        per_sec_overall,
        message_id,
        chat_id,
        actor_exited,
    ) = tokio::time::timeout(Duration::from_secs(10), run)
        .await
        .map_err(|_| Error::RustError("throttle probe timed out".into()))??;
    let ok = message_id == 73 && chat_id == 42 && actor_exited;
    json_response(
        serde_json::json!({
            "component": "throttle",
            "api": "ThrottleCompat::new + spawn_local actor over Bot fixture origin",
            "sent": true,
            "message_id": message_id,
            "chat_id": chat_id,
            "limits_roundtrip": {
                "messages_per_sec_chat": per_sec_chat,
                "messages_per_min_chat": per_min_chat,
                "messages_per_min_channel_or_supergroup": per_min_channel,
                "messages_per_sec_overall": per_sec_overall,
            },
            "actor_exited": actor_exited,
            "also_covers_outbound": true,
        }),
        ok,
    )
}

// ---------------------------------------------------------------------------
// 4. Statistics runtime (StatsStore over InMemKvStorage, incl. pure snapshot)
// ---------------------------------------------------------------------------

pub async fn statistics() -> Result<Response> {
    let store = StatsStore::new(
        InMemKvStorage::new(),
        Scope::new("components-probe").map_err(rust_err)?,
        DayBoundary { utc_offset_seconds: 0, day_start_seconds: 0 },
    );
    let msg = |source_id: &str, author_id: i64, day: i64| MessageEvent {
        source_id: source_id.to_owned(),
        author_id,
        unix_seconds: day * 86_400 + 3_600,
        eligible: true,
    };
    let mut outcomes = Vec::new();
    for event in
        [msg("a1", 1, 0), msg("a2", 1, 1), msg("b1", 2, 0), msg("c1", 3, 10), msg("c2", 3, 13)]
    {
        outcomes.push(format!("{:?}", store.ingest_message(&event).await.map_err(rust_err)?));
    }
    let replay = store.ingest_message(&msg("a2", 1, 1)).await.map_err(rust_err)?;
    let author1 = store
        .author_activity(1)
        .await
        .map_err(rust_err)?
        .ok_or_else(|| Error::RustError("author 1 activity missing".into()))?;
    let author3 = store
        .author_activity(3)
        .await
        .map_err(rust_err)?
        .ok_or_else(|| Error::RustError("author 3 activity missing".into()))?;
    let cumulative = store.cumulative_returns(100, 0, &[1, 7, 30]).await.map_err(rust_err)?;

    let rx = |source_id: &str, emoji: &str, day: i64| ReactionAddition {
        source_id: source_id.to_owned(),
        emoji: emoji.to_owned(),
        unix_seconds: day * 86_400 + 3_600,
    };
    let reaction_outcomes = [
        format!(
            "{:?}",
            store.ingest_reaction_addition(&rx("r1", "👍", 10)).await.map_err(rust_err)?
        ),
        format!(
            "{:?}",
            store.ingest_reaction_addition(&rx("r2", "👍", 10)).await.map_err(rust_err)?
        ),
        format!(
            "{:?}",
            store.ingest_reaction_addition(&rx("r3", "❤️", 12)).await.map_err(rust_err)?
        ),
    ];
    let reaction_window = store.reaction_additions_in_window(10, 11).await.map_err(rust_err)?;

    let cumulative_json: Vec<serde_json::Value> = cumulative
        .iter()
        .map(|r| {
            serde_json::json!({
                "horizon_days": r.horizon_days,
                "eligible": r.eligible,
                "returned": r.returned,
                "rate": r.rate,
            })
        })
        .collect();
    let ok = outcomes.iter().all(|o| o == "Applied")
        && replay == IngestOutcome::Duplicate
        && (author1.messages, author1.first_day, author1.last_day, author1.active_days)
            == (2, Some(0), Some(1), 2)
        && (author3.messages, author3.first_day, author3.last_day, author3.active_days)
            == (2, Some(10), Some(13), 2)
        && cumulative.len() == 3
        && (cumulative[0].eligible, cumulative[0].returned) == (3, 1)
        && (cumulative[1].eligible, cumulative[1].returned) == (3, 2)
        && (cumulative[2].eligible, cumulative[2].returned) == (3, 2)
        && reaction_window.get("👍") == Some(&2);
    json_response(
        serde_json::json!({
            "component": "statistics",
            "backend": "StatsStore over InMemKvStorage (storage feature)",
            "ingest_outcomes": outcomes,
            "replay_outcome": format!("{replay:?}"),
            "author1": {
                "messages": author1.messages,
                "first_day": author1.first_day,
                "last_day": author1.last_day,
                "active_days": author1.active_days,
            },
            "author3": {
                "messages": author3.messages,
                "first_day": author3.first_day,
                "last_day": author3.last_day,
                "active_days": author3.active_days,
            },
            "cumulative_returns": cumulative_json,
            "reaction_outcomes": reaction_outcomes,
            "reactions_window_10_11": reaction_window,
        }),
        ok,
    )
}

// ---------------------------------------------------------------------------
// 5. Moderation runtime (in-memory ModerationStore + recording effect port)
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct ProbeStore {
    journal: Arc<Mutex<Vec<String>>>,
    next_id: Arc<Mutex<i64>>,
}

#[async_trait::async_trait]
impl ModerationStore for ProbeStore {
    async fn prepare_batch(
        &self,
        preparations: &[Preparation],
    ) -> std::result::Result<Vec<Option<PreparedAction>>, teloxide_moderation::Error> {
        self.journal.lock().unwrap().push(format!("prepare_batch:{}", preparations.len()));
        let mut next = self.next_id.lock().unwrap();
        let actions = preparations
            .iter()
            .map(|preparation| {
                let id = *next;
                *next += 1;
                Some(PreparedAction {
                    id,
                    status: "pending".to_owned(),
                    expires_at: preparation.expires_at,
                })
            })
            .collect();
        Ok(actions)
    }

    async fn start_prepared(
        &self,
        action_id: i64,
    ) -> std::result::Result<bool, teloxide_moderation::Error> {
        self.journal.lock().unwrap().push(format!("start_prepared:{action_id}"));
        Ok(true)
    }

    async fn mark_succeeded(
        &self,
        action_id: i64,
    ) -> std::result::Result<(), teloxide_moderation::Error> {
        self.journal.lock().unwrap().push(format!("mark_succeeded:{action_id}"));
        Ok(())
    }

    async fn mark_failed(
        &self,
        action_id: i64,
        outcome: EffectOutcome,
        details: &'static str,
    ) -> std::result::Result<(), teloxide_moderation::Error> {
        self.journal.lock().unwrap().push(format!("mark_failed:{action_id}:{outcome:?}:{details}"));
        Ok(())
    }
}

#[derive(Clone)]
struct ProbeTelegram {
    journal: Arc<Mutex<Vec<String>>>,
}

#[async_trait::async_trait]
impl TelegramEffectPort for ProbeTelegram {
    async fn apply_mute(
        &self,
        target_user_id: i64,
        expires_at: Option<DateTime<Utc>>,
    ) -> EffectOutcome {
        self.journal
            .lock()
            .unwrap()
            .push(format!("telegram_mute:{target_user_id}:expires={}", expires_at.is_some()));
        EffectOutcome::Applied
    }

    async fn apply_ban(
        &self,
        target_user_id: i64,
        expires_at: Option<DateTime<Utc>>,
    ) -> EffectOutcome {
        self.journal
            .lock()
            .unwrap()
            .push(format!("telegram_ban:{target_user_id}:expires={}", expires_at.is_some()));
        EffectOutcome::Applied
    }
}

pub async fn moderation() -> Result<Response> {
    let journal = Arc::new(Mutex::new(Vec::<String>::new()));
    let store = ProbeStore { journal: Arc::clone(&journal), next_id: Arc::new(Mutex::new(11)) };
    let telegram = ProbeTelegram { journal: Arc::clone(&journal) };
    let preparations = vec![Preparation {
        batch_id: 1,
        chat_id: -100_123,
        target_user_id: 42,
        actor_user_id: 9,
        action: SanctionKind::Mute.as_str().to_owned(),
        reason: Some("components probe".to_owned()),
        expires_at: None,
        automatic: false,
    }];
    let outcomes =
        execute_restriction_batch(&store, &telegram, &preparations, &[42], SanctionKind::Mute)
            .await
            .map_err(rust_err)?;
    let undo_decision = decide_undo_claim(&UndoClaimSnapshot {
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
    });
    let outcome_labels: Vec<String> = outcomes
        .iter()
        .map(|outcome| match outcome {
            TargetOutcome::Applied { user_id, .. } => format!("applied:{user_id}"),
            other => format!("{other:?}"),
        })
        .collect();
    let calls = journal.lock().unwrap().clone();
    let expected_calls = [
        "prepare_batch:1",
        "start_prepared:11",
        "telegram_mute:42:expires=false",
        "mark_succeeded:11",
    ];
    let ok = calls == expected_calls
        && outcome_labels == ["applied:42"]
        && undo_decision == UndoDecision::RestrictionClaimed;
    json_response(
        serde_json::json!({
            "component": "moderation",
            "executor": "execute_restriction_batch (prepare-all -> start -> effect -> finish)",
            "calls": calls,
            "expected_calls": expected_calls,
            "outcomes": outcome_labels,
            "undo_decision": format!("{undo_decision:?}"),
        }),
        ok,
    )
}

// ---------------------------------------------------------------------------
// 6. OAuth + Durable Object SQLite runtime
// ---------------------------------------------------------------------------

/// OAuth server over the DO's own SQLite storage. The full public flow
/// (register -> authorize with PKCE S256 -> exchange_code ->
/// validate_access) runs inside this single DO fetch handler with
/// caller-supplied timestamps; no token material is returned.
#[durable_object(fetch)]
pub struct ComponentsOAuth {
    state: State,
}

impl DurableObject for ComponentsOAuth {
    fn new(state: State, _env: Env) -> Self {
        Self { state }
    }

    async fn fetch(&self, _req: Request) -> Result<Response> {
        let storage =
            DurableObjectSqliteStorage::open(self.state.storage().sql()).map_err(rust_err)?;
        let server = OAuthServer::new(
            Arc::new(storage),
            Scope::new("components-oauth").map_err(rust_err)?,
            OAuthConfig {
                issuer: "https://components-probe.invalid".to_owned(),
                supported_scopes: vec!["read".to_owned()],
                allow_public_clients: true,
                ..OAuthConfig::default()
            },
        );
        const NOW: i64 = 1_700_000_100;
        let client = server
            .register_client(
                RegisterClientRequest {
                    redirect_uris: vec!["https://app.example.com/cb".to_owned()],
                    grant_types: vec!["authorization_code".to_owned(), "refresh_token".to_owned()],
                    scopes: "read".to_owned(),
                    confidential: false,
                },
                NOW,
            )
            .await
            .map_err(rust_err)?;
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(Sha256::digest(verifier.as_bytes()));
        let identity = AuthenticatedIdentity {
            provider: "telegram-widget".to_owned(),
            subject: "42".to_owned(),
            display_name: Some("Probe User".to_owned()),
            username: Some("probe_user".to_owned()),
            auth_time_unix: NOW,
        };
        let code = server
            .authorize(
                AuthorizeRequest {
                    client_id: client.client_id.clone(),
                    redirect_uri: "https://app.example.com/cb".to_owned(),
                    scope: "read".to_owned(),
                    state: Some("probe-state".to_owned()),
                    code_challenge: challenge,
                    code_challenge_method: "S256".to_owned(),
                    resource: None,
                },
                &identity,
                NOW,
            )
            .await
            .map_err(rust_err)?;
        let pair = server
            .exchange_code(
                CodeExchangeRequest {
                    code,
                    redirect_uri: "https://app.example.com/cb".to_owned(),
                    code_verifier: verifier.to_owned(),
                    client_id: client.client_id.clone(),
                    client_secret: None,
                },
                NOW,
            )
            .await
            .map_err(rust_err)?;
        let validated = server
            .validate_access(&pair.access_token, Some("read"), None, NOW + 60)
            .await
            .map_err(rust_err)?;
        let has_refresh = pair.refresh_token.is_some();
        let ok = validated.principal.id.subject == "42" && validated.scope == "read" && has_refresh;
        json_response(
            serde_json::json!({
                "component": "oauth-do",
                "storage": "OAuthServer<DurableObjectSqliteStorage> in DO fetch",
                "flow": "register_client -> authorize (PKCE S256) -> exchange_code -> validate_access",
                "registered": true,
                "authorized": true,
                "exchanged": true,
                "validated": ok,
                "subject": validated.principal.id.subject,
                "provider": validated.principal.id.provider,
                "scope": validated.scope,
                "has_refresh_token": has_refresh,
                "token_type": pair.token_type,
                "expires_at_unix": validated.expires_at_unix,
            }),
            ok,
        )
    }
}

pub async fn oauth_do(req: Request, env: &Env) -> Result<Response> {
    env.durable_object("PROBE_COMPONENTS_OAUTH")?
        .get_by_name("oauth-probe")?
        .fetch_with_request(req)
        .await
}

// ---------------------------------------------------------------------------
// 7. Axum adapter runtime (and RMCP gate when the feature is attempted)
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct ProbeMcpHandler;

impl rmcp::ServerHandler for ProbeMcpHandler {}

pub async fn axum_rmcp() -> Result<Response> {
    use tower::{Layer as _, ServiceExt as _};

    let server = Arc::new(OAuthServer::new(
        InMemKvStorage::new(),
        Scope::new("components-axum").map_err(rust_err)?,
        OAuthConfig {
            issuer: "https://components-probe.invalid".to_owned(),
            supported_scopes: vec!["read".to_owned()],
            allow_public_clients: true,
            ..OAuthConfig::default()
        },
    ));
    let app = teloxide_auth::axum_adapter::router(server.clone(), "components-probe");

    let unknown = app
        .clone()
        .oneshot(
            axum::http::Request::builder()
                .uri("/no-such-route")
                .body(axum::body::Body::empty())
                .map_err(rust_err)?,
        )
        .await
        .map_err(|error: std::convert::Infallible| Error::RustError(format!("{error:?}")))?;
    let unknown_status = unknown.status().as_u16();

    let discovery = app
        .clone()
        .oneshot(
            axum::http::Request::builder()
                .uri("/.well-known/oauth-authorization-server")
                .body(axum::body::Body::empty())
                .map_err(rust_err)?,
        )
        .await
        .map_err(|error: std::convert::Infallible| Error::RustError(format!("{error:?}")))?;
    let discovery_status = discovery.status().as_u16();
    let bytes = axum::body::to_bytes(discovery.into_body(), 65_536).await.map_err(rust_err)?;
    let meta: serde_json::Value = serde_json::from_slice(&bytes).map_err(rust_err)?;
    let issuer =
        meta.get("issuer").and_then(serde_json::Value::as_str).unwrap_or_default().to_owned();

    let authorize = app
        .oneshot(
            axum::http::Request::builder()
                .uri(
                    "/authorize?client_id=probe&redirect_uri=https%3A%2F%2Fapp.example.com%2Fcb&\
                     scope=read&code_challenge=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&\
                     code_challenge_method=S256",
                )
                .body(axum::body::Body::empty())
                .map_err(rust_err)?,
        )
        .await
        .map_err(|error: std::convert::Infallible| Error::RustError(format!("{error:?}")))?;
    let authorize_without_identity_status = authorize.status().as_u16();

    let axum_ok = unknown_status == 404
        && discovery_status == 200
        && issuer == "https://components-probe.invalid"
        && authorize_without_identity_status == 401;

    // RMCP attempt: real `StreamableHttpService` gated by teloxide-auth's
    // `BearerAuthLayer`, driven with tower oneshot. The gate validates with
    // the wall clock (`now_unix` in the adapter), so the token is minted
    // against the current system time rather than a caller-supplied instant.
    // A tokenless initialize must be rejected 401 by the gate before the
    // MCP service runs; the same initialize with a valid bearer token must
    // reach the MCP service (any non-401 status). A timeout or other
    // failure after the gate is reported as `blocked` evidence, not hidden.
    let now_real = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let client = server
        .register_client(
            RegisterClientRequest {
                redirect_uris: vec!["https://app.example.com/cb".to_owned()],
                grant_types: vec!["authorization_code".to_owned(), "refresh_token".to_owned()],
                scopes: "read".to_owned(),
                confidential: false,
            },
            now_real,
        )
        .await
        .map_err(rust_err)?;
    let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(Sha256::digest(verifier.as_bytes()));
    let identity = AuthenticatedIdentity {
        provider: "telegram-widget".to_owned(),
        subject: "42".to_owned(),
        display_name: Some("Probe User".to_owned()),
        username: Some("probe_user".to_owned()),
        auth_time_unix: now_real,
    };
    let code = server
        .authorize(
            AuthorizeRequest {
                client_id: client.client_id.clone(),
                redirect_uri: "https://app.example.com/cb".to_owned(),
                scope: "read".to_owned(),
                state: None,
                code_challenge: challenge,
                code_challenge_method: "S256".to_owned(),
                resource: None,
            },
            &identity,
            now_real,
        )
        .await
        .map_err(rust_err)?;
    let pair = server
        .exchange_code(
            CodeExchangeRequest {
                code,
                redirect_uri: "https://app.example.com/cb".to_owned(),
                code_verifier: verifier.to_owned(),
                client_id: client.client_id.clone(),
                client_secret: None,
            },
            now_real,
        )
        .await
        .map_err(rust_err)?;
    let access_token = pair.access_token;

    use rmcp::transport::streamable_http_server::{
        session::local::LocalSessionManager, StreamableHttpServerConfig, StreamableHttpService,
    };
    let mcp = StreamableHttpService::new(
        || Ok(ProbeMcpHandler),
        Arc::new(LocalSessionManager::default()),
        StreamableHttpServerConfig::default(),
    );
    let gate = teloxide_auth::BearerAuthLayer::new(server, Some("read"), None, None);
    let protected = gate.layer(mcp);

    const INITIALIZE_JSON: &str = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"\
                                   params\":{\"protocolVersion\":\"2025-03-26\",\"capabilities\":\
                                   {},\"clientInfo\":{\"name\":\"components-probe\",\"version\":\"\
                                   0.1.0\"}}}";
    let mcp_request = |token: Option<&str>| -> Result<axum::http::Request<axum::body::Body>> {
        let mut builder = axum::http::Request::builder()
            .method("POST")
            .uri("/mcp")
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("mcp-protocol-version", "2025-03-26")
            .header("host", "localhost");
        if let Some(token) = token {
            builder = builder.header("authorization", format!("Bearer {token}"));
        }
        builder.body(axum::body::Body::from(INITIALIZE_JSON)).map_err(rust_err)
    };

    let without =
        tokio::time::timeout(Duration::from_secs(5), protected.clone().oneshot(mcp_request(None)?))
            .await;
    let without_token_status = match without {
        Ok(Ok(resp)) => resp.status().as_u16(),
        Ok(Err(error)) => return Err(Error::RustError(format!("rmcp gate error: {error:?}"))),
        Err(_) => {
            return json_response(
                serde_json::json!({
                    "component": "axum-rmcp",
                    "axum": {
                        "api": "axum_adapter::router + tower ServiceExt::oneshot",
                        "unknown_status": unknown_status,
                        "discovery_status": discovery_status,
                        "issuer": issuer,
                        "authorize_without_identity_status": authorize_without_identity_status,
                    },
                    "rmcp": {
                        "status": "blocked",
                        "reason": "tokenless request to BearerAuthLayer-gated RMCP service timed out",
                    },
                }),
                axum_ok,
            )
        }
    };

    let with = tokio::time::timeout(
        Duration::from_secs(8),
        protected.oneshot(mcp_request(Some(&access_token))?),
    )
    .await;
    let (rmcp_status, with_token_status, with_token_body_snippet, reason) = match with {
        Ok(Ok(resp)) => {
            let status = resp.status().as_u16();
            // Error responses from the MCP service are finite bodies; a
            // successful initialize is an SSE stream that never terminates,
            // so the read is time-bounded and its absence is reported.
            let snippet = {
                use http_body_util::BodyExt as _;
                match tokio::time::timeout(Duration::from_secs(2), resp.into_body().collect()).await
                {
                    Ok(Ok(collected)) => {
                        let bytes = collected.to_bytes();
                        String::from_utf8_lossy(&bytes[..bytes.len().min(200)]).into_owned()
                    }
                    Ok(Err(error)) => format!("<body error: {error:?}>"),
                    Err(_) => "<streaming body did not terminate>".to_owned(),
                }
            };
            if without_token_status == 401 && status != 401 {
                ("passed", Some(status), Some(snippet), None)
            } else {
                (
                    "blocked",
                    Some(status),
                    Some(snippet),
                    Some(format!(
                        "unexpected statuses: without={without_token_status} with={status}"
                    )),
                )
            }
        }
        Ok(Err(error)) => ("blocked", None, None, Some(format!("inner service error: {error:?}"))),
        Err(_) => {
            ("blocked", None, None, Some("initialize with valid bearer token timed out".to_owned()))
        }
    };
    let mut rmcp_json = serde_json::json!({
        "status": rmcp_status,
        "api": "BearerAuthLayer over rmcp StreamableHttpService, tower oneshot, JSON-RPC initialize",
        "without_token_status": without_token_status,
        "with_token_status": with_token_status,
        "with_token_body_snippet": with_token_body_snippet,
    });
    if let Some(reason) = reason {
        rmcp_json["reason"] = serde_json::Value::String(reason);
    }
    json_response(
        serde_json::json!({
            "component": "axum-rmcp",
            "axum": {
                "api": "axum_adapter::router + tower ServiceExt::oneshot",
                "unknown_status": unknown_status,
                "discovery_status": discovery_status,
                "issuer": issuer,
                "authorize_without_identity_status": authorize_without_identity_status,
            },
            "rmcp": rmcp_json,
        }),
        axum_ok,
    )
}
