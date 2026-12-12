//! Shared sanction executor: prepare-all → start → Telegram effect →
//! finish, per target. Detector/policy decisions happen before this
//! crate; rendering of outcomes stays with the transport adapter.
//!
//! Phase 1 scope: the apply-restriction path (mute/ban/auto_mute) shared
//! by manual commands and warn escalation. Undo/revoke/restore paths and
//! sender-chat operations keep their existing direct repo calls until
//! later phases (see docs/TELOXIDE_MODERATION_CANDIDATES.md).
//!
//! This crate has no teloxide/sqlx dependencies: durable storage and
//! Telegram effects are injected through ports (`ModerationStore`,
//! `TelegramEffectPort`) implemented by the host application.

use async_trait::async_trait;
use chrono::{DateTime, Utc};

/// Sanction intent kinds the restriction executor drives. `Warn` is not
/// an executor kind: warnings are recorded by the host store directly
/// and only escalate into a mute through this path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SanctionKind {
    Mute,
    Ban,
    AutoMute,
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
#[async_trait]
pub trait ModerationStore: Send + Sync {
    async fn prepare_batch(
        &self,
        preparations: &[Preparation],
    ) -> anyhow::Result<Vec<Option<PreparedAction>>>;

    async fn start_prepared(&self, action_id: i64) -> anyhow::Result<bool>;

    async fn mark_succeeded(&self, action_id: i64) -> anyhow::Result<()>;

    async fn mark_failed(
        &self,
        action_id: i64,
        outcome: EffectOutcome,
        details: &'static str,
    ) -> anyhow::Result<()>;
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
}

/// Per-target result of an executor run. Rendering texts from these
/// variants is the transport adapter's job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetOutcome {
    /// A restriction is already active; nothing was prepared.
    AlreadyLimited { user_id: i64 },
    /// The same action was already applied earlier.
    AlreadyApplied {
        user_id: i64,
        expires_at: Option<DateTime<Utc>>,
    },
    /// A previous attempt was definitively rejected by Telegram.
    PreviouslyFailed { user_id: i64 },
    /// Previous outcome is unconfirmed; repeating is forbidden.
    Uncertain { user_id: i64 },
    /// Prepared row carries a status this executor does not drive.
    UnsupportedStatus { user_id: i64, status: String },
    /// Another handler already started this action.
    AlreadyRunning { user_id: i64 },
    /// Applied in Telegram and recorded.
    Applied {
        user_id: i64,
        expires_at: Option<DateTime<Utc>>,
    },
    /// Applied in Telegram, but recording the outcome failed; the
    /// action must be reconciled from Telegram state, not retried.
    AppliedUnrecorded { user_id: i64 },
    /// Telegram definitively rejected the action.
    Rejected { user_id: i64 },
    /// Telegram outcome is uncertain.
    Unknown { user_id: i64 },
}

/// DB status classification (wire strings are part of the durable
/// contract and must not change): applied/failed/unknown|processing/
/// pending are driven; anything else is unsupported for this executor.
enum PreparedStatus {
    Applied,
    Failed,
    Uncertain,
    Pending,
    Unsupported,
}

fn status_of(status: &str) -> PreparedStatus {
    match status {
        "applied" => PreparedStatus::Applied,
        "failed" => PreparedStatus::Failed,
        "unknown" | "processing" => PreparedStatus::Uncertain,
        "pending" => PreparedStatus::Pending,
        _ => PreparedStatus::Unsupported,
    }
}

/// Execute one restriction batch through store + Telegram ports.
///
/// `preparations` and `target_user_ids` are aligned positionally (the
/// adapter built preparations from targets in order). All intents are
/// reserved in one store transaction before the first Telegram effect,
/// preserving the existing batch-atomicity contract.
pub async fn execute_restriction_batch<S, T>(
    store: &S,
    telegram: &T,
    preparations: &[Preparation],
    target_user_ids: &[i64],
    kind: SanctionKind,
) -> anyhow::Result<Vec<TargetOutcome>>
where
    S: ModerationStore,
    T: TelegramEffectPort,
{
    anyhow::ensure!(
        preparations.len() == target_user_ids.len(),
        "preparations and targets must align"
    );
    let prepared = store.prepare_batch(preparations).await?;
    let mut outcomes = Vec::with_capacity(target_user_ids.len());
    for (&user_id, prepared) in target_user_ids.iter().zip(prepared) {
        let Some(prepared) = prepared else {
            outcomes.push(TargetOutcome::AlreadyLimited { user_id });
            continue;
        };
        let action_id = prepared.id;
        let expires_at = prepared.expires_at;
        match status_of(&prepared.status) {
            PreparedStatus::Applied => {
                outcomes.push(TargetOutcome::AlreadyApplied {
                    user_id,
                    expires_at,
                });
                continue;
            }
            PreparedStatus::Failed => {
                outcomes.push(TargetOutcome::PreviouslyFailed { user_id });
                continue;
            }
            PreparedStatus::Uncertain => {
                outcomes.push(TargetOutcome::Uncertain { user_id });
                continue;
            }
            PreparedStatus::Pending => {}
            _ => {
                outcomes.push(TargetOutcome::UnsupportedStatus {
                    user_id,
                    status: prepared.status.clone(),
                });
                continue;
            }
        }
        if !store.start_prepared(action_id).await? {
            outcomes.push(TargetOutcome::AlreadyRunning { user_id });
            continue;
        }
        let outcome = if kind == SanctionKind::Ban {
            telegram.apply_ban(user_id, expires_at).await
        } else {
            telegram.apply_mute(user_id, expires_at).await
        };
        match outcome {
            EffectOutcome::Applied => match store.mark_succeeded(action_id).await {
                Ok(()) => outcomes.push(TargetOutcome::Applied {
                    user_id,
                    expires_at,
                }),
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
        ) -> anyhow::Result<Vec<Option<PreparedAction>>> {
            self.record("prepare".to_string());
            Ok(self.prepared.clone())
        }

        async fn start_prepared(&self, action_id: i64) -> anyhow::Result<bool> {
            self.record(format!("start:{action_id}"));
            Ok(self.start_result)
        }

        async fn mark_succeeded(&self, action_id: i64) -> anyhow::Result<()> {
            self.record(format!("succeed:{action_id}"));
            if self.fail_on_succeed {
                anyhow::bail!("store unavailable");
            }
            Ok(())
        }

        async fn mark_failed(
            &self,
            action_id: i64,
            outcome: EffectOutcome,
            details: &'static str,
        ) -> anyhow::Result<()> {
            self.record(format!("fail:{action_id}:{outcome:?}:{details}"));
            if self.fail_on_mark_failed {
                anyhow::bail!("store unavailable");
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
        Some(PreparedAction {
            id,
            status: status.to_string(),
            expires_at: None,
        })
    }

    fn preparations(count: usize) -> Vec<Preparation> {
        (0..count)
            .map(|_| Preparation {
                batch_id: 1,
                chat_id: -100,
                target_user_id: 0,
                actor_user_id: 9,
                action: "mute".to_string(),
                reason: None,
                expires_at: None,
                automatic: false,
            })
            .collect()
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
            calls: store_calls.clone(),
        };
        let telegram = FakeTelegram {
            outcome: EffectOutcome::Applied,
            calls: telegram_calls.clone(),
        };
        let outcomes = execute_restriction_batch(
            &store,
            &telegram,
            &preparations(1),
            &[42],
            SanctionKind::Mute,
        )
        .await
        .unwrap();
        assert_eq!(
            outcomes,
            vec![TargetOutcome::Applied {
                user_id: 42,
                expires_at: None
            }]
        );
        assert_eq!(
            *store_calls.lock().unwrap(),
            ["prepare", "start:11", "succeed:11"]
        );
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
                calls: store_calls.clone(),
            };
            let telegram = FakeTelegram {
                outcome,
                calls: telegram_calls.clone(),
            };
            let outcomes = execute_restriction_batch(
                &store,
                &telegram,
                &preparations(1),
                &[42],
                SanctionKind::Ban,
            )
            .await
            .unwrap();
            assert_eq!(outcomes, vec![expected]);
            assert_eq!(
                *store_calls.lock().unwrap(),
                ["prepare", "start:11", expected_call]
            );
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
            calls: Arc::new(Mutex::new(Vec::new())),
        };
        let telegram_calls = Arc::new(Mutex::new(Vec::new()));
        let telegram = FakeTelegram {
            outcome: EffectOutcome::Applied,
            calls: telegram_calls.clone(),
        };
        let outcomes = execute_restriction_batch(
            &store,
            &telegram,
            &preparations(6),
            &[1, 2, 3, 4, 5, 6],
            SanctionKind::Mute,
        )
        .await
        .unwrap();
        assert!(telegram_calls.lock().unwrap().is_empty());
        assert!(matches!(outcomes[0], TargetOutcome::AlreadyLimited { .. }));
        assert!(matches!(outcomes[1], TargetOutcome::AlreadyApplied { .. }));
        assert!(matches!(
            outcomes[2],
            TargetOutcome::PreviouslyFailed { .. }
        ));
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
            calls: Arc::new(Mutex::new(Vec::new())),
        };
        let telegram_calls = Arc::new(Mutex::new(Vec::new()));
        let telegram = FakeTelegram {
            outcome: EffectOutcome::Applied,
            calls: telegram_calls.clone(),
        };
        let outcomes = execute_restriction_batch(
            &store,
            &telegram,
            &preparations(1),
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
            calls: Arc::new(Mutex::new(Vec::new())),
        };
        let outcomes = execute_restriction_batch(
            &store,
            &telegram,
            &preparations(1),
            &[42],
            SanctionKind::Mute,
        )
        .await
        .unwrap();
        assert!(matches!(
            outcomes[0],
            TargetOutcome::AppliedUnrecorded { .. }
        ));
    }
    #[tokio::test]
    async fn mark_failed_store_error_still_returns_classified_outcome() {
        let store = FakeStore {
            prepared: vec![prepared(11, "pending")],
            start_result: true,
            fail_on_succeed: false,
            fail_on_mark_failed: true,
            calls: Arc::new(Mutex::new(Vec::new())),
        };
        let telegram = FakeTelegram {
            outcome: EffectOutcome::Unknown,
            calls: Arc::new(Mutex::new(Vec::new())),
        };
        let outcomes = execute_restriction_batch(
            &store,
            &telegram,
            &preparations(1),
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
            calls: Arc::new(Mutex::new(Vec::new())),
        };
        let telegram_calls = Arc::new(Mutex::new(Vec::new()));
        let telegram = FakeTelegram {
            outcome: EffectOutcome::Applied,
            calls: telegram_calls.clone(),
        };
        let outcomes = execute_restriction_batch(
            &store,
            &telegram,
            &preparations(1),
            &[42],
            SanctionKind::Mute,
        )
        .await
        .unwrap();
        assert_eq!(
            outcomes,
            vec![TargetOutcome::Applied {
                user_id: 42,
                expires_at: expires,
            }]
        );
        assert_eq!(*telegram_calls.lock().unwrap(), ["mute:42:true"]);
    }
}
