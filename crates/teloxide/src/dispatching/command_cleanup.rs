//! Universal bot-command message cleanup for message handlers.
//!
//! Opt-in by policy: the default ([`CommandCleanupPolicy::Never`]) leaves
//! messages untouched, preserving the historical dispatcher behaviour.
//! Recognition reuses the stock [`BotCommands::parse`] used by
//! `filter_command` — this module is not a second parser. Without the
//! unrecognized opt-in it never deletes ordinary text or commands
//! addressed to other bots; with the opt-in, unknown commands whose
//! token carries a punctuation prefix (`/`, `!`, …) and is addressed
//! to this bot are deleted after routing completes unhandled.

use super::UpdateHandler;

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

/// Business-success predicate evaluated for `OnSuccess` after the
/// inner handler completes technically successfully.
pub type BusinessSuccessHook = Arc<dyn Fn(&Message) -> bool + Send + Sync + 'static>;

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
    /// Optional business-success predicate for `OnSuccess`.
    ///
    /// `Break(Ok(()))` from the inner handler only proves technical
    /// completion, not business success (the handler may have denied,
    /// no-oped, or partially applied the command while returning
    /// `Ok`). When this hook is set, `OnSuccess` deletes only if the
    /// hook also returns `true` for the message; it is evaluated only
    /// on technical success and only for recognized commands. A
    /// panicking hook is contained: the deletion is skipped, the
    /// handler outcome is unchanged, and the panic is logged.
    /// `None` (default) means technical success is sufficient.
    pub business_success: Option<BusinessSuccessHook>,
}

impl Default for CommandCleanupConfig {
    fn default() -> Self {
        Self {
            policy: CommandCleanupPolicy::Never,
            delete_unrecognized_addressed: false,
            command_filter: None,
            chat_filter: None,
            business_success: None,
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
/// adapter. Callers compute `recognized` (stock parse matched a known
/// command name and scope filters passed), `addressed_unrecognized`
/// (stock parse returned `UnknownCommand` — the command is addressed
/// to this bot but unknown to this enum), evaluate the business hook
/// on technical success, and pass `outcome = None` before running the
/// inner handler, `Some(..)` afterwards. Async execution, dptree
/// internals, and the Telegram effect are covered by integration
/// tests, not by this function.
///
/// Unrecognized addressed commands (when opted in) are deleted *after*
/// the inner routing completes with `Continue` — i.e. no wrapped
/// branch handled the update — regardless of `policy`. For that
/// guarantee to cover the whole route, place this wrapper around the
/// entire dispatch entry, not around a single branch: a per-branch
/// wrapper cannot know whether a later branch would have handled the
/// command, and its `Continue` only means "not handled here".
fn cleanup_decision(
    policy: CommandCleanupPolicy,
    delete_unrecognized_addressed: bool,
    recognized: bool,
    addressed_unrecognized: bool,
    already_deleted: bool,
    business_success: Option<bool>,
    outcome: Option<InnerOutcome>,
) -> CleanupTiming {
    if already_deleted {
        return CleanupTiming::Never;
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
            if delete_unrecognized_addressed
                && addressed_unrecognized
                && outcome == InnerOutcome::Continue
            {
                return CleanupTiming::After;
            }
            if !recognized {
                return CleanupTiming::Never;
            }
            match policy {
                CommandCleanupPolicy::OnCompleted if outcome != InnerOutcome::Continue => {
                    CleanupTiming::After
                }
                CommandCleanupPolicy::OnSuccess
                    if outcome == InnerOutcome::BreakOk && business_success.unwrap_or(true) =>
                {
                    CleanupTiming::After
                }
                _ => CleanupTiming::Never,
            }
        }
    }
}

/// Stock-parser-based classification of a message text for cleanup.
/// Recognition and addressing come from `C::parse` itself (no second
/// parser): argument errors (`TooFew`/`TooMany`/`IncorrectFormat`/
/// `Custom`) mean the command name matched, hence recognized;
/// `UnknownCommand` means addressed to this bot but unknown to this
/// enum (custom prefixes/separators and aliases included);
/// `WrongBotName` means addressed to a different bot. For hand-written
/// `BotCommands` implementations the "argument errors imply the name
/// matched" reading is an assumption about that implementation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParseClass {
    Recognized,
    UnknownAddressed,
    Foreign,
    /// Not a command at all (plain text): stock parser yields
    /// `UnknownCommand` for any unmatched header, so command shape
    /// additionally requires a punctuation prefix (`/`, `!`, …).
    /// Word-character prefixes (custom word commands) fail closed:
    /// never treated as addressed.
    NotACommand,
}

fn classify_parse<C>(text: &str, bot_name: &str) -> ParseClass
where
    C: BotCommands,
{
    use crate::utils::command::ParseError;
    match C::parse(text, bot_name) {
        Ok(_) => ParseClass::Recognized,
        Err(ParseError::UnknownCommand(token)) => match token.chars().next() {
            Some(prefix) if !prefix.is_alphanumeric() => ParseClass::UnknownAddressed,
            _ => ParseClass::NotACommand,
        },
        Err(ParseError::WrongBotName(_)) => ParseClass::Foreign,
        Err(_) => ParseClass::Recognized,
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
    /// For the unrecognized opt-in to be route-complete, wrap the
    /// entire dispatch entry (all branches), not a single branch:
    /// deletion happens only when the wrapped routing completes with
    /// `Continue` (nobody handled the update). A per-branch wrapper
    /// cannot know whether a later branch would have handled it.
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
                    let (recognized, addressed_unrecognized) = match &message {
                        Some(message) if message.ephemeral_message_id.is_none() => {
                            // Missing `Me` dep degrades gracefully: with
                            // an empty bot name the stock parser still
                            // classifies no-mention commands, and mention
                            // commands classify as foreign (never deleted).
                            let bot_name = deps
                                .try_get::<Me>()
                                .and_then(|me| me.user.username.clone())
                                .unwrap_or_default();
                            let text = message.text().or_else(|| message.caption()).unwrap_or("");
                            let word = command_word(text).unwrap_or("");
                            let in_scope = config.matches_filters(word, message.chat.id);
                            let class = classify_parse::<C>(text, &bot_name);
                            (
                                in_scope && class == ParseClass::Recognized,
                                in_scope && class == ParseClass::UnknownAddressed,
                            )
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
                    // Business-success hook: evaluated only on technical
                    // success for recognized commands; a panic is
                    // contained (logged, treated as not-successful) and
                    // never alters the handler outcome.
                    let business_success = if config.policy == CommandCleanupPolicy::OnSuccess
                        && recognized
                        && !deleted
                        && outcome == InnerOutcome::BreakOk
                    {
                        config.business_success.as_ref().map(|hook| {
                            let message_ref = message.as_ref().expect("recognized implies message");
                            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                hook(message_ref)
                            })) {
                                Ok(success) => success,
                                Err(_) => {
                                    log::warn!("command cleanup business-success hook panicked");
                                    false
                                }
                            }
                        })
                    } else {
                        None
                    };
                    if cleanup_decision(
                        config.policy,
                        config.delete_unrecognized_addressed,
                        recognized,
                        addressed_unrecognized,
                        deleted,
                        business_success,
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
        // Before-phase decisions (outcome=None, business=None).
        for (policy, recognized, expected) in [
            (OnRecognized, true, CleanupTiming::Before),
            (OnRecognized, false, CleanupTiming::Never),
            (OnCompleted, true, CleanupTiming::Never),
            (OnSuccess, true, CleanupTiming::Never),
            (Never, true, CleanupTiming::Never),
        ] {
            assert_eq!(
                cleanup_decision(policy, false, recognized, false, false, None, None),
                expected,
                "{policy:?} recognized={recognized}"
            );
        }
        // Unrecognized addressed deletes only AFTER a Continue outcome,
        // for every policy, and only with the opt-in (route-complete
        // semantics: handled-by-some-branch Break never deletes).
        for policy in [Never, OnRecognized, OnCompleted, OnSuccess] {
            assert_eq!(
                cleanup_decision(policy, true, false, true, false, None, None),
                CleanupTiming::Never,
                "{policy:?} before-phase"
            );
            assert_eq!(
                cleanup_decision(
                    policy,
                    true,
                    false,
                    true,
                    false,
                    None,
                    Some(InnerOutcome::Continue)
                ),
                CleanupTiming::After,
                "{policy:?} continue"
            );
            assert_eq!(
                cleanup_decision(
                    policy,
                    true,
                    false,
                    true,
                    false,
                    None,
                    Some(InnerOutcome::BreakOk)
                ),
                CleanupTiming::Never,
                "{policy:?} handled-break"
            );
            assert_eq!(
                cleanup_decision(
                    policy,
                    false,
                    false,
                    true,
                    false,
                    None,
                    Some(InnerOutcome::Continue)
                ),
                CleanupTiming::Never,
                "{policy:?} opt-out"
            );
        }
        // After-phase decisions for recognized commands.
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
                cleanup_decision(policy, false, true, false, false, None, Some(outcome)),
                expected,
                "{policy:?} {outcome:?}"
            );
            assert_eq!(
                cleanup_decision(policy, false, false, false, false, None, Some(outcome)),
                CleanupTiming::Never,
                "{policy:?} {outcome:?} unrecognized"
            );
            assert_eq!(
                cleanup_decision(policy, false, true, false, true, None, Some(outcome)),
                CleanupTiming::Never,
                "{policy:?} {outcome:?} already-deleted"
            );
        }
        // Business hook gates only OnSuccess technical success.
        assert_eq!(
            cleanup_decision(
                OnSuccess,
                false,
                true,
                false,
                false,
                Some(false),
                Some(InnerOutcome::BreakOk)
            ),
            CleanupTiming::Never
        );
        assert_eq!(
            cleanup_decision(
                OnSuccess,
                false,
                true,
                false,
                false,
                Some(true),
                Some(InnerOutcome::BreakOk)
            ),
            CleanupTiming::After
        );
        assert_eq!(
            cleanup_decision(
                OnCompleted,
                false,
                true,
                false,
                false,
                Some(false),
                Some(InnerOutcome::BreakErr)
            ),
            CleanupTiming::After
        );
    }

    #[test]
    fn addressing_and_word_extraction() {
        assert_eq!(command_word("/start@Bot arg"), Some("start"));
        assert_eq!(command_word("plain"), None);
        assert_eq!(command_word("/"), None);
        // Stock-parser classification (single source of truth):
        assert_eq!(classify_parse::<Cmd>("/test", "CleanupBot"), ParseClass::Recognized);
        assert_eq!(classify_parse::<Cmd>("/test@CleanupBot", "CleanupBot"), ParseClass::Recognized);
        assert_eq!(classify_parse::<Cmd>("/test@OtherBot", "CleanupBot"), ParseClass::Foreign);
        assert_eq!(
            classify_parse::<Cmd>("/unknown@CleanupBot", "CleanupBot"),
            ParseClass::UnknownAddressed
        );
        assert_eq!(classify_parse::<Cmd>("/unknown", "CleanupBot"), ParseClass::UnknownAddressed);
        // Leading space: stock header is empty -> not a command at all.
        assert_eq!(
            classify_parse::<Cmd>(" /test@CleanupBot", "CleanupBot"),
            ParseClass::NotACommand
        );
        assert_eq!(classify_parse::<Cmd>("plain text", "CleanupBot"), ParseClass::NotACommand);
        // Newline inside mention (default separator is space): stock
        // parser treats whole token as header -> WrongBotName here
        // would be Foreign; with a matching mention it is Unknown for
        // unknown names and Recognized check happens on the header.
        assert_ne!(
            classify_parse::<Cmd>("/test@CleanupBot\nargs", "CleanupBot"),
            ParseClass::Recognized
        );
    }

    #[derive(BotCommands, Clone)]
    #[command(rename_rule = "lowercase")]
    enum CmdA {
        Test,
    }

    #[derive(BotCommands, Clone)]
    #[command(rename_rule = "lowercase")]
    enum CmdB {
        Other,
    }

    #[derive(BotCommands, Clone)]
    #[command(rename_rule = "lowercase")]
    enum CmdBang {
        #[command(prefix = "!")]
        Test,
    }

    fn two_enum_handler(
        cfg: CommandCleanupConfig,
        events: Arc<Mutex<Vec<String>>>,
    ) -> UpdateHandler<crate::RequestError> {
        let branch_a = Update::filter_message().filter_command::<CmdA>().endpoint({
            let events = Arc::clone(&events);
            move |_cmd: CmdA| {
                let events = Arc::clone(&events);
                async move {
                    events.lock().unwrap().push("handlerA".to_string());
                    Ok(())
                }
            }
        });
        let branch_b = Update::filter_message().filter_command::<CmdB>().endpoint({
            let events = Arc::clone(&events);
            move |_cmd: CmdB| {
                let events = Arc::clone(&events);
                async move {
                    events.lock().unwrap().push("handlerB".to_string());
                    Ok(())
                }
            }
        });
        let group: UpdateHandler<crate::RequestError> =
            dptree::entry().cleanup_command::<CmdA, Bot>(cfg).branch(branch_a).branch(branch_b);
        dptree::entry().branch(group).endpoint(|_: Update| async { Ok(()) })
    }

    #[tokio::test]
    async fn two_enum_routing_never_deletes_handled_by_other_branch() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let url = spawn_server(Arc::clone(&events), 200, r#"{"ok":true,"result":true}"#);
        let bot = Bot::new("123:test").set_api_url(url.parse().unwrap());
        let mut cfg = config(CommandCleanupPolicy::Never);
        cfg.delete_unrecognized_addressed = true;
        let handler = two_enum_handler(cfg, Arc::clone(&events));

        // Handled by branch B (other enum): must NOT be deleted as unknown.
        let result = dispatch(&handler, "/other", bot.clone()).await;
        assert!(matches!(result, ControlFlow::Break(Ok(()))), "{result:?}");
        assert_eq!(delete_count(&events.lock().unwrap()), 0);
        assert!(
            events.lock().unwrap().contains(&"handlerB".to_string()),
            "events={:?}",
            events.lock().unwrap()
        );

        // Unknown addressed command: nobody handles it -> deleted once,
        // after routing completes (fallback endpoint still breaks).
        let result = dispatch(&handler, "/unknown@CleanupBot", bot.clone()).await;
        assert!(matches!(result, ControlFlow::Break(Ok(()))), "{result:?}");
        assert_eq!(delete_count(&events.lock().unwrap()), 1);

        // Foreign mention: never deleted.
        let result = dispatch(&handler, "/unknown@OtherBot", bot).await;
        assert!(matches!(result, ControlFlow::Break(Ok(()))), "{result:?}");
        assert_eq!(delete_count(&events.lock().unwrap()), 1);
    }

    #[tokio::test]
    async fn custom_prefix_enum_recognizes_and_unknowns() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let url = spawn_server(Arc::clone(&events), 200, r#"{"ok":true,"result":true}"#);
        let bot = Bot::new("123:test").set_api_url(url.parse().unwrap());
        let handler: UpdateHandler<crate::RequestError> = dptree::entry().branch(
            Update::filter_message()
                .cleanup_command::<CmdBang, Bot>(config(CommandCleanupPolicy::OnSuccess))
                .filter_command::<CmdBang>()
                .endpoint({
                    let events = Arc::clone(&events);
                    move |_cmd: CmdBang| {
                        let events = Arc::clone(&events);
                        async move {
                            events.lock().unwrap().push("handler".to_string());
                            Ok(())
                        }
                    }
                }),
        );

        let result = dispatch(&handler, "!test", bot.clone()).await;
        assert!(matches!(result, ControlFlow::Break(Ok(()))), "{result:?}");
        assert_eq!(delete_count(&events.lock().unwrap()), 1);

        // Slash form is unknown for the bang enum and (without the
        // unrecognized opt-in) must not be deleted; no branch handles
        // it, so dispatch continues.
        let result = dispatch(&handler, "/test", bot).await;
        assert!(matches!(result, ControlFlow::Continue(_)), "{result:?}");
        assert_eq!(delete_count(&events.lock().unwrap()), 1);
    }

    fn make_edited_update(text: &str) -> Update {
        let mut update = make_update(text);
        let UpdateKind::Message(message) = update.kind.clone() else { unreachable!() };
        update.kind = UpdateKind::EditedMessage(message);
        update
    }

    #[tokio::test]
    async fn edited_updates_are_never_deleted() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let url = spawn_server(Arc::clone(&events), 200, r#"{"ok":true,"result":true}"#);
        let bot = Bot::new("123:test").set_api_url(url.parse().unwrap());
        let handler = build(config(CommandCleanupPolicy::OnSuccess), true, Arc::clone(&events));
        let result = handler.dispatch(deps![make_edited_update("/test"), make_me(), bot]).await;
        assert!(matches!(result, ControlFlow::Continue(_)), "{result:?}");
        assert_eq!(delete_count(&events.lock().unwrap()), 0);
    }

    fn make_caption_update(caption: &str) -> Update {
        let mut update = make_update("");
        let UpdateKind::Message(mut message) = update.kind.clone() else { unreachable!() };
        let MessageKind::Common(common) = &mut message.kind else { unreachable!() };
        common.media_kind = MediaKind::Photo(teloxide_core::types::MediaPhoto {
            photo: vec![teloxide_core::types::PhotoSize {
                file: teloxide_core::types::FileMeta {
                    id: teloxide_core::types::FileId("file1".to_owned()),
                    unique_id: teloxide_core::types::FileUniqueId("unique1".to_owned()),
                    size: 0,
                },
                width: 10,
                height: 10,
            }],
            caption: Some(caption.to_owned()),
            caption_entities: vec![],
            show_caption_above_media: false,
            has_media_spoiler: false,
            media_group_id: None,
        });
        update.kind = UpdateKind::Message(message);
        update
    }

    #[tokio::test]
    async fn caption_commands_are_recognized_and_cleaned() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let url = spawn_server(Arc::clone(&events), 200, r#"{"ok":true,"result":true}"#);
        let bot = Bot::new("123:test").set_api_url(url.parse().unwrap());
        let handler = build(config(CommandCleanupPolicy::OnSuccess), true, Arc::clone(&events));
        let result = handler.dispatch(deps![make_caption_update("/test"), make_me(), bot]).await;
        assert!(matches!(result, ControlFlow::Break(Ok(()))), "{result:?}");
        assert_eq!(delete_count(&events.lock().unwrap()), 1);
        assert!(events.lock().unwrap().contains(&"handler".to_string()));
    }

    #[tokio::test]
    async fn missing_me_dep_degrades_gracefully() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let url = spawn_server(Arc::clone(&events), 200, r#"{"ok":true,"result":true}"#);
        let bot = Bot::new("123:test").set_api_url(url.parse().unwrap());
        // No filter_command downstream (it would require Me); wrapper
        // alone around a plain endpoint exercises the cleanup path.
        let handler: UpdateHandler<crate::RequestError> = dptree::entry().branch(
            Update::filter_message()
                .cleanup_command::<Cmd, Bot>(config(CommandCleanupPolicy::OnSuccess))
                .endpoint({
                    let events = Arc::clone(&events);
                    move |_msg: Message| {
                        let events = Arc::clone(&events);
                        async move {
                            events.lock().unwrap().push("handler".to_string());
                            Ok(())
                        }
                    }
                }),
        );

        // No-mention command still recognized with empty bot name.
        let result = handler.dispatch(deps![make_update("/test"), bot.clone()]).await;
        assert!(matches!(result, ControlFlow::Break(Ok(()))), "{result:?}");
        assert_eq!(delete_count(&events.lock().unwrap()), 1);

        // Mentioned command cannot be classified without Me: not deleted.
        let result = handler.dispatch(deps![make_update("/test@CleanupBot"), bot]).await;
        assert!(matches!(result, ControlFlow::Break(Ok(()))), "{result:?}");
        assert_eq!(delete_count(&events.lock().unwrap()), 1);
    }

    #[tokio::test]
    async fn business_hook_gates_on_success_and_panic_is_contained() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let url = spawn_server(Arc::clone(&events), 200, r#"{"ok":true,"result":true}"#);
        let bot = Bot::new("123:test").set_api_url(url.parse().unwrap());

        let mut deny = config(CommandCleanupPolicy::OnSuccess);
        deny.business_success = Some(Arc::new(|_| false));
        let handler = build(deny, true, Arc::clone(&events));
        let _ = dispatch(&handler, "/test", bot.clone()).await;
        assert_eq!(delete_count(&events.lock().unwrap()), 0);

        let mut panic_hook = config(CommandCleanupPolicy::OnSuccess);
        panic_hook.business_success = Some(Arc::new(|_| panic!("hook boom")));
        let handler = build(panic_hook, true, Arc::clone(&events));
        let result = dispatch(&handler, "/test", bot.clone()).await;
        assert!(matches!(result, ControlFlow::Break(Ok(()))), "{result:?}");
        assert_eq!(delete_count(&events.lock().unwrap()), 0);

        let mut allow = config(CommandCleanupPolicy::OnSuccess);
        allow.business_success = Some(Arc::new(|_| true));
        let handler = build(allow, true, Arc::clone(&events));
        let _ = dispatch(&handler, "/test", bot).await;
        assert_eq!(delete_count(&events.lock().unwrap()), 1);
    }

    #[tokio::test]
    async fn cancellation_after_recognized_delete_keeps_single_attempt() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let url = spawn_server(Arc::clone(&events), 200, r#"{"ok":true,"result":true}"#);
        let bot = Bot::new("123:test").set_api_url(url.parse().unwrap());
        let handler: UpdateHandler<crate::RequestError> = dptree::entry().branch(
            Update::filter_message()
                .cleanup_command::<Cmd, Bot>(config(CommandCleanupPolicy::OnRecognized))
                .filter_command::<Cmd>()
                .endpoint({
                    let events = Arc::clone(&events);
                    move |_cmd: Cmd| {
                        let events = Arc::clone(&events);
                        async move {
                            events.lock().unwrap().push("handler".to_string());
                            std::future::pending::<Result<(), crate::RequestError>>().await
                        }
                    }
                }),
        );

        let task = tokio::spawn(async move {
            handler.dispatch(deps![make_update("/test"), make_me(), bot]).await
        });
        // Wait until the handler has started (delete must already be done).
        for _ in 0..100 {
            if events.lock().unwrap().contains(&"handler".to_string()) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        task.abort();
        let _ = task.await;
        assert_eq!(delete_count(&events.lock().unwrap()), 1);
    }

    #[tokio::test]
    async fn redelivery_deletes_once_per_dispatch() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let url = spawn_server(Arc::clone(&events), 200, r#"{"ok":true,"result":true}"#);
        let bot = Bot::new("123:test").set_api_url(url.parse().unwrap());
        let handler = build(config(CommandCleanupPolicy::OnSuccess), true, Arc::clone(&events));
        let update = make_update("/test");
        for _ in 0..2 {
            let result = handler.dispatch(deps![update.clone(), make_me(), bot.clone()]).await;
            assert!(matches!(result, ControlFlow::Break(Ok(()))), "{result:?}");
        }
        let recorded = events.lock().unwrap().clone();
        assert_eq!(delete_count(&recorded), 2, "{recorded:?}");
        assert_eq!(recorded.iter().filter(|e| *e == "handler").count(), 2, "{recorded:?}");
    }
}
