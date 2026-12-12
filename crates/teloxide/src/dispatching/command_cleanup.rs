//! Universal bot-command message cleanup for message handlers.
//!
//! Opt-in by policy: the default ([`CommandCleanupPolicy::Never`]) leaves
//! messages untouched, preserving the historical dispatcher behaviour.
//! Recognition reuses the stock [`BotCommands::parse`] used by
//! `filter_command` — this module is not a second parser, and it never
//! deletes ordinary text or commands addressed to other bots.

use super::{handler_ext::parse_for_me, UpdateHandler};

use crate::{
    types::{ChatId, Me, Message, Update, UpdateKind},
    utils::command::BotCommands,
};
use dptree::{prelude::DependencyMap, HandlerSignature, Type};
use std::{collections::BTreeMap, ops::ControlFlow, panic::Location, sync::Arc};
use teloxide_core::requests::Requester;

/// When a recognized command message is deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CommandCleanupPolicy {
    /// Never delete (default; historical behaviour).
    #[default]
    Never,
    /// Delete as soon as the command is recognized, before the wrapped
    /// handler runs. Hosts that need durable state must record their
    /// intent in an earlier handler: once deleted, the message cannot
    /// be re-read from Telegram.
    OnRecognized,
    /// Delete after the wrapped handler finishes, regardless of its
    /// outcome (handled or errored), as long as it handled the update.
    OnCompleted,
    /// Delete only after the wrapped handler completes successfully.
    OnSuccess,
}

/// Filter over the raw command word (without `/`/`@mention`).
pub type CommandWordFilter = Arc<dyn Fn(&str) -> bool + Send + Sync + 'static>;

/// Filter over the chat a cleanup applies to.
pub type ChatScopeFilter = Arc<dyn Fn(ChatId) -> bool + Send + Sync + 'static>;

/// Configuration for [`UpdateHandlerCommandCleanupExt::cleanup_command`].
#[derive(Clone)]
pub struct CommandCleanupConfig {
    pub policy: CommandCleanupPolicy,
    /// Also delete bot-command-shaped messages addressed to this bot
    /// that no command handler recognized. Off by default: unknown
    /// commands to this bot stay visible unless explicitly opted in.
    pub delete_unrecognized_addressed: bool,
    /// Optional filter over the raw command word (without `/` and
    /// `@mention`, e.g. `"start"`). `None` matches every command.
    pub command_filter: Option<CommandWordFilter>,
    /// Optional scope restriction by chat. `None` matches every chat.
    pub chat_filter: Option<ChatScopeFilter>,
}

impl Default for CommandCleanupConfig {
    fn default() -> Self {
        Self {
            policy: CommandCleanupPolicy::Never,
            delete_unrecognized_addressed: false,
            command_filter: None,
            chat_filter: None,
        }
    }
}

impl CommandCleanupConfig {
    fn matches_filters(&self, word: &str, chat_id: ChatId) -> bool {
        self.command_filter.as_ref().is_none_or(|filter| filter(word))
            && self.chat_filter.as_ref().is_none_or(|filter| filter(chat_id))
    }

    fn is_active(&self) -> bool {
        self.policy != CommandCleanupPolicy::Never || self.delete_unrecognized_addressed
    }
}

/// Outcome of the wrapped handler, reduced to what cleanup timing needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InnerOutcome {
    /// Handler chain continued (update not handled here).
    Continue,
    /// Handler broke with an `Ok` result.
    BreakOk,
    /// Handler broke with an `Err` result.
    BreakErr,
}

/// When the cleanup deletion for one update happens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CleanupTiming {
    Never,
    Before,
    After,
}

/// Pure composite cleanup decision — the formalizable boundary of this
/// adapter. Callers compute `recognized` (stock `C::parse` succeeded
/// and scope filters passed) and `addressed_unrecognized` (stock-style
/// addressing, see [`addressed_to_bot`]) and pass `outcome = None`
/// before running the inner handler, `Some(..)` afterwards.
/// Async execution and dptree internals are covered by integration
/// tests, not by this function.
///
/// Unrecognized addressed commands (when opted in) are deleted
/// *before* the inner handler regardless of `policy`: there is no
/// handler outcome to wait for on that path.
fn cleanup_decision(
    policy: CommandCleanupPolicy,
    delete_unrecognized_addressed: bool,
    recognized: bool,
    addressed_unrecognized: bool,
    already_deleted: bool,
    outcome: Option<InnerOutcome>,
) -> CleanupTiming {
    if delete_unrecognized_addressed && addressed_unrecognized {
        return CleanupTiming::Before;
    }
    match outcome {
        None => {
            if policy == CommandCleanupPolicy::OnRecognized && recognized {
                CleanupTiming::Before
            } else {
                CleanupTiming::Never
            }
        }
        Some(outcome) => {
            if already_deleted || !recognized {
                return CleanupTiming::Never;
            }
            match policy {
                CommandCleanupPolicy::OnCompleted if outcome != InnerOutcome::Continue => {
                    CleanupTiming::After
                }
                CommandCleanupPolicy::OnSuccess if outcome == InnerOutcome::BreakOk => {
                    CleanupTiming::After
                }
                _ => CleanupTiming::Never,
            }
        }
    }
}

/// The stock parser's header: text up to the first space (the default
/// `BotCommands` separator). Mirrors `splitn(2, ' ')` in the generated
/// `parse`, so classification here cannot diverge on leading
/// whitespace or embedded newlines the way a whitespace tokenizer would.
fn command_header(text: &str) -> &str {
    text.split(' ').next().unwrap_or(text)
}

/// Raw command word from the stock-style header (leading `/` and any
/// `@mention` stripped; case preserved — matching is the filter's
/// business, mirroring the generated parser's case-sensitive match).
fn command_word(text: &str) -> Option<&str> {
    let rest = command_header(text).strip_prefix('/')?;
    let word = rest.split_once('@').map_or(rest, |(word, _)| word);
    (!word.is_empty()).then_some(word)
}

/// Whether the text's command (if any) is addressed to this bot,
/// mirroring the generated parser's mention rule: header is split at
/// the first `@`; a mention must be non-empty, contain no further `@`,
/// and match a primary or active bot username case-insensitively. No mention
/// means addressed (stock parses it against any bot name).
fn addressed_to_bot(text: &str, me: &Me) -> bool {
    let Some(rest) = command_header(text).strip_prefix('/') else {
        return false;
    };
    match rest.split_once('@') {
        None => !rest.is_empty(),
        Some((word, mention)) => {
            !word.is_empty()
                && !mention.is_empty()
                && !mention.contains('@')
                && (me
                    .user
                    .username
                    .as_deref()
                    .is_some_and(|name| mention.eq_ignore_ascii_case(name))
                    || me
                        .active_usernames
                        .iter()
                        .flatten()
                        .any(|name| mention.eq_ignore_ascii_case(name)))
        }
    }
}

async fn delete_quietly<B>(bot: &B, message: &Message) -> bool
where
    B: Requester + Sync,
{
    // Cleanup must never change the handler outcome: failures are
    // logged and swallowed, and the command is never re-executed.
    // Returns whether the deletion was acknowledged.
    match bot.delete_message(message.chat.id, message.id).await {
        Ok(_) => true,
        Err(error) => {
            log::warn!(
                "command cleanup failed chat={} message={}: {error}",
                message.chat.id.0,
                message.id.0
            );
            false
        }
    }
}

fn prepend_obligations<B>(
    inner: &HandlerSignature,
    location: &'static Location<'static>,
) -> HandlerSignature
where
    B: Requester + Send + Sync + 'static,
{
    let mut obligations: BTreeMap<Type, &'static Location<'static>> = [
        (Type::of::<Update>(), location),
        (Type::of::<Me>(), location),
        (Type::of::<B>(), location),
    ]
    .into_iter()
    .collect();
    match inner {
        HandlerSignature::Entry => HandlerSignature::Other {
            obligations,
            guaranteed_outcomes: Default::default(),
            conditional_outcomes: Default::default(),
            continues: true,
        },
        HandlerSignature::Other {
            obligations: inner_obligations,
            guaranteed_outcomes,
            conditional_outcomes,
            continues,
        } => {
            for (ty, location) in inner_obligations {
                obligations.entry(*ty).or_insert(*location);
            }
            HandlerSignature::Other {
                obligations,
                guaranteed_outcomes: guaranteed_outcomes.clone(),
                conditional_outcomes: conditional_outcomes.clone(),
                continues: *continues,
            }
        }
    }
}

/// Extension methods for opt-in command-message cleanup on update handlers.
pub trait UpdateHandlerCommandCleanupExt<E> {
    /// Wraps this handler with command-message cleanup per `config`.
    ///
    /// Recognition uses the stock `C::parse` (the same parser as
    /// `filter_command`); the wrapper is meant to sit around a handler
    /// chain that already filters by `C`:
    ///
    /// ```ignore
    /// Update::filter_message()
    ///     .cleanup_command::<MyCommands, _>(config)
    ///     .filter_command::<MyCommands>()
    ///     .endpoint(handler)
    /// ```
    ///
    /// Place the wrapper before `filter_command` so unrecognized
    /// addressed commands also pass through it.
    ///
    /// Dependency requirements added by the wrapper: [`Update`],
    /// [`Me`] and the bot client type `B` (cloned from the dependency
    /// map to issue `delete_message`). Cleanup failures are logged and
    /// never alter the handler outcome. Ephemeral messages are never
    /// deletion targets (the plain `delete_message` payload carries no
    /// ephemeral addressing).
    fn cleanup_command<C, B>(self, config: CommandCleanupConfig) -> Self
    where
        C: BotCommands + Send + Sync + 'static,
        B: Requester + Clone + Send + Sync + 'static;
}

impl<E: Send + 'static> UpdateHandlerCommandCleanupExt<E> for UpdateHandler<E> {
    #[track_caller]
    fn cleanup_command<C, B>(self, config: CommandCleanupConfig) -> Self
    where
        C: BotCommands + Send + Sync + 'static,
        B: Requester + Clone + Send + Sync + 'static,
    {
        if !config.is_active() {
            return self;
        }
        let signature = prepend_obligations::<B>(self.sig(), Location::caller());
        let description = self.description().clone();
        let config = Arc::new(config);

        dptree::from_fn_with_description(
            description,
            move |deps: DependencyMap, cont| {
                let inner = self.clone();
                let config = Arc::clone(&config);
                async move {
                    // Message is read from the Update dep (not a Message
                    // dep, which only exists downstream of
                    // `filter_message`), so the wrapper works placed
                    // before or after the message/command filters.
                    let message = deps.try_get::<Update>().and_then(|update| match &update.kind {
                        UpdateKind::Message(message) => Some(message.clone()),
                        _ => None,
                    });
                    let (recognized, addressed_unrecognized) =
                        match (&message, deps.try_get::<Me>()) {
                            (Some(message), Some(me)) if message.ephemeral_message_id.is_none() => {
                                let text =
                                    message.text().or_else(|| message.caption()).unwrap_or("");
                                let word = command_word(text).unwrap_or("");
                                let in_scope = config.matches_filters(word, message.chat.id);
                                let recognized = in_scope && parse_for_me::<C>(text, &me).is_some();
                                let addressed_unrecognized =
                                    !recognized && in_scope && addressed_to_bot(text, &me);
                                (recognized, addressed_unrecognized)
                            }
                            _ => (false, false),
                        };

                    let bot = deps.try_get::<B>();
                    let mut deleted = false;
                    if cleanup_decision(
                        config.policy,
                        config.delete_unrecognized_addressed,
                        recognized,
                        addressed_unrecognized,
                        false,
                        None,
                    ) == CleanupTiming::Before
                    {
                        if let (Some(message), Some(bot)) = (&message, &bot) {
                            deleted = delete_quietly(&**bot, message).await;
                        }
                    }

                    let result = inner.execute(deps, cont).await;

                    let outcome = match &result {
                        ControlFlow::Continue(_) => InnerOutcome::Continue,
                        ControlFlow::Break(Ok(())) => InnerOutcome::BreakOk,
                        ControlFlow::Break(Err(_)) => InnerOutcome::BreakErr,
                    };
                    if cleanup_decision(
                        config.policy,
                        config.delete_unrecognized_addressed,
                        recognized,
                        addressed_unrecognized,
                        deleted,
                        Some(outcome),
                    ) == CleanupTiming::After
                    {
                        if let (Some(message), Some(bot)) = (&message, &bot) {
                            delete_quietly(&**bot, message).await;
                        }
                    }
                    result
                }
            },
            signature,
        )
    }
}

#[cfg(test)]
#[cfg(feature = "macros")]
mod tests {
    use super::*;
    use crate::{
        dispatching::{handler_ext::HandlerExt, UpdateFilterExt},
        utils::command::BotCommands,
        Bot,
    };
    use chrono::DateTime;
    use dptree::deps;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        ops::ControlFlow,
        sync::{Arc, Mutex},
    };
    use teloxide_core::types::{
        Chat, ChatId, ChatKind, ChatPrivate, LinkPreviewOptions, Me, MediaKind, MediaText, Message,
        MessageCommon, MessageId, MessageKind, Update, UpdateId, UpdateKind, User, UserId,
    };

    #[derive(BotCommands, Clone)]
    #[command(rename_rule = "lowercase")]
    enum Cmd {
        Test,
        Other,
    }

    fn make_update(text: &str) -> Update {
        let date = DateTime::from_timestamp(1_569_518_829, 0).unwrap();
        Update {
            id: UpdateId(326_170_274),
            kind: UpdateKind::Message(Message {
                via_bot: None,
                id: MessageId(5042),
                thread_id: None,
                from: Some(User {
                    id: UserId(109_998_024),
                    is_bot: false,
                    first_name: "User".to_owned(),
                    last_name: None,
                    username: Some("user".to_owned()),
                    language_code: Some(String::from("en")),
                    is_premium: false,
                    added_to_attachment_menu: false,
                }),
                sender_chat: None,
                sender_tag: None,
                is_topic_message: false,
                is_paid_post: false,
                suggested_post_info: None,
                sender_business_bot: None,
                receiver_user: None,
                ephemeral_message_id: None,
                date,
                chat: Chat {
                    id: ChatId(-1001),
                    kind: ChatKind::Private(ChatPrivate {
                        username: Some("chat".to_owned()),
                        first_name: Some("Chat".to_owned()),
                        last_name: None,
                    }),
                },
                direct_messages_topic: None,
                kind: MessageKind::Common(MessageCommon {
                    reply_to_message: None,
                    forward_origin: None,
                    external_reply: None,
                    quote: None,
                    edit_date: None,
                    media_kind: MediaKind::Text(MediaText {
                        text: text.to_owned(),
                        entities: vec![],
                        link_preview_options: Some(LinkPreviewOptions {
                            is_disabled: true,
                            url: None,
                            prefer_small_media: false,
                            prefer_large_media: false,
                            show_above_text: false,
                        }),
                    }),
                    reply_markup: None,
                    author_signature: None,
                    paid_star_count: None,
                    effect_id: None,
                    is_automatic_forward: false,
                    has_protected_content: false,
                    reply_to_checklist_task_id: None,
                    reply_to_poll_option_id: None,
                    guest_query_id: None,
                    guest_bot_caller_user: None,
                    guest_bot_caller_chat: None,
                    reply_to_story: None,
                    sender_boost_count: None,
                    is_from_offline: false,
                    business_connection_id: None,
                    api_kwargs: Default::default(),
                }),
            }),
        }
    }

    fn make_me() -> Me {
        Me {
            user: User {
                id: UserId(42),
                is_bot: true,
                first_name: "Bot".to_owned(),
                last_name: None,
                username: Some("CleanupBot".to_owned()),
                language_code: None,
                is_premium: false,
                added_to_attachment_menu: false,
            },
            can_join_groups: false,
            can_read_all_group_messages: false,
            supports_inline_queries: false,
            supports_join_request_queries: false,
            active_usernames: None,
            inline_query_placeholder: None,
            needs_inline_query_location: false,
            can_connect_to_business: false,
            supports_guest_queries: false,
            allows_users_to_create_topics: false,
            has_topics_enabled: false,
            has_topic_sidebar: false,
            can_manage_bots: false,
            has_main_web_app: false,
        }
    }

    /// Minimal HTTP server recording request lines; responds with the
    /// configured status/body to every request.
    fn spawn_server(events: Arc<Mutex<Vec<String>>>, status: u16, body: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let events = Arc::clone(&events);
                let response_body = body;
                std::thread::spawn(move || {
                    stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).ok();
                    let mut buf = Vec::new();
                    let mut chunk = [0_u8; 4096];
                    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
                    loop {
                        match stream.read(&mut chunk) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                buf.extend_from_slice(&chunk[..n]);
                                let text = String::from_utf8_lossy(&buf);
                                if let Some(header_end) = text.find("\r\n\r\n") {
                                    let content_length = text[..header_end]
                                        .lines()
                                        .find_map(|line| {
                                            line.to_ascii_lowercase()
                                                .strip_prefix("content-length:")
                                                .and_then(|v| v.trim().parse::<usize>().ok())
                                        })
                                        .unwrap_or(0);
                                    if buf.len() >= header_end + 4 + content_length {
                                        break;
                                    }
                                }
                                if std::time::Instant::now() > deadline {
                                    break;
                                }
                            }
                        }
                    }
                    let request = String::from_utf8_lossy(&buf).into_owned();
                    let first_line = request.lines().next().unwrap_or("").to_owned();
                    let req_body = request.split("\r\n\r\n").nth(1).unwrap_or("").to_owned();
                    events.lock().unwrap().push(format!("http:{first_line} body:{req_body}"));
                    let status_text = if status == 200 { "OK" } else { "ERR" };
                    let response = format!(
                        "HTTP/1.1 {status} {status_text}\r\nContent-Type: \
                         application/json\r\nContent-Length: {}\r\nConnection: \
                         close\r\n\r\n{response_body}",
                        response_body.len()
                    );
                    let _ = stream.write_all(response.as_bytes());
                });
            }
        });
        format!("http://{addr}")
    }

    fn build(
        config: CommandCleanupConfig,
        handler_ok: bool,
        events: Arc<Mutex<Vec<String>>>,
    ) -> UpdateHandler<crate::RequestError> {
        dptree::entry().branch(
            Update::filter_message()
                .cleanup_command::<Cmd, Bot>(config)
                .filter_command::<Cmd>()
                .endpoint(move |_cmd: Cmd| {
                    let events = Arc::clone(&events);
                    async move {
                        events.lock().unwrap().push("handler".to_string());
                        if handler_ok {
                            Ok(())
                        } else {
                            Err(crate::RequestError::Io(std::io::Error::other("boom").into()))
                        }
                    }
                }),
        )
    }

    fn config(policy: CommandCleanupPolicy) -> CommandCleanupConfig {
        CommandCleanupConfig { policy, ..Default::default() }
    }

    fn delete_count(events: &[String]) -> usize {
        events.iter().filter(|e| e.to_ascii_lowercase().contains("deletemessage")).count()
    }

    async fn dispatch(
        handler: &UpdateHandler<crate::RequestError>,
        text: &str,
        bot: Bot,
    ) -> ControlFlow<Result<(), crate::RequestError>, dptree::prelude::DependencyMap> {
        handler.dispatch(deps![make_update(text), make_me(), bot]).await
    }

    #[tokio::test]
    async fn never_policy_keeps_message_and_runs_handler() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let url = spawn_server(Arc::clone(&events), 200, r#"{"ok":true,"result":true}"#);
        let bot = Bot::new("123:test").set_api_url(url.parse().unwrap());
        let handler = build(config(CommandCleanupPolicy::Never), true, Arc::clone(&events));
        let result = dispatch(&handler, "/test", bot).await;
        assert!(matches!(result, ControlFlow::Break(Ok(()))));
        assert_eq!(delete_count(&events.lock().unwrap()), 0);
        assert!(events.lock().unwrap().contains(&"handler".to_string()));
    }

    #[tokio::test]
    async fn on_recognized_deletes_before_handler() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let url = spawn_server(Arc::clone(&events), 200, r#"{"ok":true,"result":true}"#);
        let bot = Bot::new("123:test").set_api_url(url.parse().unwrap());
        let handler = build(config(CommandCleanupPolicy::OnRecognized), true, Arc::clone(&events));
        let result = dispatch(&handler, "/test", bot).await;
        assert!(matches!(result, ControlFlow::Break(Ok(()))));
        let recorded = events.lock().unwrap().clone();
        assert_eq!(delete_count(&recorded), 1, "{recorded:?}");
        let delete_event =
            recorded.iter().find(|e| e.to_ascii_lowercase().contains("deletemessage")).unwrap();
        assert!(delete_event.contains(r#""chat_id":-1001"#), "{delete_event}");
        assert!(delete_event.contains(r#""message_id":5042"#), "{delete_event}");
        let delete_at =
            recorded.iter().position(|e| e.to_ascii_lowercase().contains("deletemessage")).unwrap();
        let handler_at = recorded.iter().position(|e| e == "handler").unwrap();
        assert!(delete_at < handler_at, "{recorded:?}");
    }

    #[tokio::test]
    async fn on_completed_deletes_even_when_handler_errors() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let url = spawn_server(Arc::clone(&events), 200, r#"{"ok":true,"result":true}"#);
        let bot = Bot::new("123:test").set_api_url(url.parse().unwrap());
        let handler = build(config(CommandCleanupPolicy::OnCompleted), false, Arc::clone(&events));
        let result = dispatch(&handler, "/test", bot).await;
        assert!(matches!(result, ControlFlow::Break(Err(_))));
        assert_eq!(delete_count(&events.lock().unwrap()), 1);
    }

    #[tokio::test]
    async fn on_success_skips_delete_when_handler_errors() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let url = spawn_server(Arc::clone(&events), 200, r#"{"ok":true,"result":true}"#);
        let bot = Bot::new("123:test").set_api_url(url.parse().unwrap());
        let handler = build(config(CommandCleanupPolicy::OnSuccess), false, Arc::clone(&events));
        let result = dispatch(&handler, "/test", bot).await;
        assert!(matches!(result, ControlFlow::Break(Err(_))));
        assert_eq!(delete_count(&events.lock().unwrap()), 0);
    }

    #[tokio::test]
    async fn cleanup_failure_does_not_change_outcome() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let url = spawn_server(
            Arc::clone(&events),
            400,
            r#"{"ok":false,"error_code":400,"description":"Bad Request"}"#,
        );
        let bot = Bot::new("123:test").set_api_url(url.parse().unwrap());
        let handler = build(config(CommandCleanupPolicy::OnSuccess), true, Arc::clone(&events));
        let result = dispatch(&handler, "/test", bot).await;
        assert!(matches!(result, ControlFlow::Break(Ok(()))), "{result:?}");
        assert_eq!(delete_count(&events.lock().unwrap()), 1);
    }

    #[tokio::test]
    async fn unrecognized_addressed_opt_in_only_for_this_bot() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let url = spawn_server(Arc::clone(&events), 200, r#"{"ok":true,"result":true}"#);
        let bot = Bot::new("123:test").set_api_url(url.parse().unwrap());
        let mut cfg = config(CommandCleanupPolicy::Never);
        cfg.delete_unrecognized_addressed = true;
        let handler = build(cfg, true, Arc::clone(&events));

        let result = dispatch(&handler, "/unknown@CleanupBot", bot.clone()).await;
        // Unrecognized: cleanup happened, handler chain continued.
        assert!(matches!(result, ControlFlow::Continue(_)), "{result:?}");
        assert_eq!(delete_count(&events.lock().unwrap()), 1);

        let result = dispatch(&handler, "/unknown@OtherBot", bot.clone()).await;
        assert!(matches!(result, ControlFlow::Continue(_)), "{result:?}");
        assert_eq!(delete_count(&events.lock().unwrap()), 1);

        let result = dispatch(&handler, "plain text", bot).await;
        assert!(matches!(result, ControlFlow::Continue(_)), "{result:?}");
        assert_eq!(delete_count(&events.lock().unwrap()), 1);
    }

    #[tokio::test]
    async fn cleanup_matches_filter_command_for_active_aliases() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let url = spawn_server(Arc::clone(&events), 200, r#"{"ok":true,"result":true}"#);
        let bot = Bot::new("123:test").set_api_url(url.parse().unwrap());
        let mut me = make_me();
        me.active_usernames = Some(vec!["CleanupAlias".to_owned()]);
        let mut cfg = config(CommandCleanupPolicy::OnSuccess);
        cfg.delete_unrecognized_addressed = true;
        let handler = build(cfg, true, Arc::clone(&events));

        let result = handler
            .dispatch(deps![make_update("/test@cleanupalias"), me.clone(), bot.clone()])
            .await;
        assert!(matches!(result, ControlFlow::Break(Ok(()))), "{result:?}");
        assert_eq!(delete_count(&events.lock().unwrap()), 1);

        let result = handler.dispatch(deps![make_update("/unknown@CleanupAlias"), me, bot]).await;
        assert!(matches!(result, ControlFlow::Continue(_)), "{result:?}");
        assert_eq!(delete_count(&events.lock().unwrap()), 2);
    }

    #[tokio::test]
    async fn command_and_chat_filters_scope_cleanup() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let url = spawn_server(Arc::clone(&events), 200, r#"{"ok":true,"result":true}"#);
        let bot = Bot::new("123:test").set_api_url(url.parse().unwrap());

        let mut by_command = config(CommandCleanupPolicy::OnSuccess);
        by_command.command_filter = Some(Arc::new(|word| word == "other"));
        let handler = build(by_command, true, Arc::clone(&events));
        let _ = dispatch(&handler, "/test", bot.clone()).await;
        assert_eq!(delete_count(&events.lock().unwrap()), 0);

        let mut by_chat = config(CommandCleanupPolicy::OnSuccess);
        by_chat.chat_filter = Some(Arc::new(|chat_id| chat_id != ChatId(-1001)));
        let handler = build(by_chat, true, Arc::clone(&events));
        let _ = dispatch(&handler, "/test", bot).await;
        assert_eq!(delete_count(&events.lock().unwrap()), 0);
    }

    #[test]
    fn pure_policy_table() {
        use CommandCleanupPolicy::{Never, OnCompleted, OnRecognized, OnSuccess};
        // Before-phase decisions.
        for (policy, recognized, expected) in [
            (OnRecognized, true, CleanupTiming::Before),
            (OnRecognized, false, CleanupTiming::Never),
            (OnCompleted, true, CleanupTiming::Never),
            (OnSuccess, true, CleanupTiming::Never),
            (Never, true, CleanupTiming::Never),
        ] {
            assert_eq!(
                cleanup_decision(policy, false, recognized, false, false, None),
                expected,
                "{policy:?} recognized={recognized}"
            );
        }
        // Unrecognized opt-in deletes before regardless of policy.
        for policy in [Never, OnRecognized, OnCompleted, OnSuccess] {
            assert_eq!(
                cleanup_decision(policy, true, false, true, false, None),
                CleanupTiming::Before,
                "{policy:?}"
            );
            assert_eq!(
                cleanup_decision(policy, false, false, true, false, None),
                CleanupTiming::Never,
                "{policy:?} opt-out"
            );
        }
        // After-phase decisions.
        for (policy, outcome, expected) in [
            (OnCompleted, InnerOutcome::BreakOk, CleanupTiming::After),
            (OnCompleted, InnerOutcome::BreakErr, CleanupTiming::After),
            (OnCompleted, InnerOutcome::Continue, CleanupTiming::Never),
            (OnSuccess, InnerOutcome::BreakOk, CleanupTiming::After),
            (OnSuccess, InnerOutcome::BreakErr, CleanupTiming::Never),
            (OnSuccess, InnerOutcome::Continue, CleanupTiming::Never),
            (Never, InnerOutcome::BreakOk, CleanupTiming::Never),
            (OnRecognized, InnerOutcome::BreakOk, CleanupTiming::Never),
        ] {
            assert_eq!(
                cleanup_decision(policy, false, true, false, false, Some(outcome)),
                expected,
                "{policy:?} {outcome:?}"
            );
            // Not recognized or already deleted: never again.
            assert_eq!(
                cleanup_decision(policy, false, false, false, false, Some(outcome)),
                CleanupTiming::Never,
                "{policy:?} {outcome:?} unrecognized"
            );
            assert_eq!(
                cleanup_decision(policy, false, true, false, true, Some(outcome)),
                CleanupTiming::Never,
                "{policy:?} {outcome:?} already-deleted"
            );
        }
    }

    #[test]
    fn addressing_and_word_extraction() {
        let me = make_me();
        assert_eq!(command_word("/start@Bot arg"), Some("start"));
        assert_eq!(command_word("plain"), None);
        assert_eq!(command_word("/"), None);
        assert!(addressed_to_bot("/cmd@CleanupBot", &me));
        assert!(addressed_to_bot("/cmd@cleanupbot", &me));
        assert!(addressed_to_bot("/cmd", &me));
        assert!(!addressed_to_bot("/cmd@OtherBot", &me));
        assert!(!addressed_to_bot("not a command", &me));
        // Stock-parser parity: leading space or newline inside the
        // mention means the generated parser would not recognize this
        // as addressed either.
        assert!(!addressed_to_bot(" /cmd@CleanupBot", &me));
        assert!(!addressed_to_bot("/cmd@CleanupBot\nargs", &me));
        assert!(!addressed_to_bot("/cmd@", &me));
        let mut no_primary = make_me();
        no_primary.user.username = None;
        assert!(!addressed_to_bot("/cmd@", &no_primary));
    }
}
