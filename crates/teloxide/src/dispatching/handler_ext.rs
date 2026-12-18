use crate::{
    dispatching::{
        dialogue::{GetChatId, Storage},
        DpHandlerDescription,
    },
    types::{Me, Message},
    utils::command::{BotCommands, ParseError},
};
use dptree::Handler;

use std::fmt::Debug;

/// Extension methods for working with `dptree` handlers.
pub trait HandlerExt<Output> {
    /// Returns a handler that accepts a parsed command `C`.
    /// See [`filter_command()`] for how custom parsers are invoked.
    ///
    ///
    /// ## Dependency requirements
    ///
    ///  - [`crate::types::Message`]
    ///  - [`crate::types::Me`]
    #[must_use]
    fn filter_command<C>(self) -> Self
    where
        C: BotCommands + Send + Sync + 'static;

    /// Returns a handler that accepts a parsed command `C` if the command
    /// contains a bot mention, for example `/start@my_bot`.
    /// See [`filter_mention_command()`] for how custom parsers are invoked.
    ///
    ///
    /// ## Dependency requirements
    ///
    ///  - [`crate::types::Message`]
    ///  - [`crate::types::Me`]
    #[must_use]
    fn filter_mention_command<C>(self) -> Self
    where
        C: BotCommands + Send + Sync + 'static;

    /// Passes [`Dialogue<D, S>`] and `D` as handler dependencies.
    ///
    /// It does so by the following steps:
    ///
    ///  1. If an incoming update has no chat ID ([`GetChatId::chat_id`] returns
    ///     `None`), the rest of the chain will not be executed. Otherwise,
    ///     passes `Dialogue::new(storage, chat_id)` forwards.
    ///  2. If [`Dialogue::get_or_default`] on the passed dialogue returns `Ok`,
    ///     passes the dialogue state forwards. Otherwise, logs an error and the
    ///     rest of the chain is not executed.
    ///
    /// On a storage error, unset and legacy `"panic"` settings log and skip
    /// the update. An unrecognized value warns and follows the unset behavior.
    /// The `"default"` setting may recover a decode error only if storage
    /// supports conditional recovery; it never resets on a transport error.
    ///
    /// ## Dependency requirements
    ///
    ///  - `Arc<S>`
    ///  - `Upd`
    ///
    /// [`Dialogue<D, S>`]: super::dialogue::Dialogue
    /// [`Dialogue::get_or_default`]: super::dialogue::Dialogue::get_or_default
    #[must_use]
    fn enter_dialogue<Upd, S, D>(self) -> Self
    where
        S: Storage<D> + ?Sized + Send + Sync + 'static,
        <S as Storage<D>>::Error: Debug + Send,
        D: Default + Clone + Send + Sync + 'static,
        Upd: GetChatId + Clone + Send + Sync + 'static;
}

impl<Output> HandlerExt<Output> for Handler<'static, Output, DpHandlerDescription>
where
    Output: Send + Sync + 'static,
{
    fn filter_command<C>(self) -> Self
    where
        C: BotCommands + Send + Sync + 'static,
    {
        self.chain(filter_command::<C, Output>())
    }

    fn filter_mention_command<C>(self) -> Self
    where
        C: BotCommands + Send + Sync + 'static,
    {
        self.chain(filter_mention_command::<C, Output>())
    }

    fn enter_dialogue<Upd, S, D>(self) -> Self
    where
        S: Storage<D> + ?Sized + Send + Sync + 'static,
        <S as Storage<D>>::Error: Debug + Send,
        D: Default + Clone + Send + Sync + 'static,
        Upd: GetChatId + Clone + Send + Sync + 'static,
    {
        self.chain(super::dialogue::enter::<Upd, S, D, Output>())
    }
}

// Let BotCommands identify the command header: a custom command separator or
// prefix need not follow whitespace-based Telegram command syntax.
fn parse_for_me<C: BotCommands>(text: &str, me: &Me) -> Option<C> {
    let primary = me.user.username.as_deref().unwrap_or_default();
    match C::parse(text, primary) {
        Ok(command) => Some(command),
        Err(ParseError::WrongBotName(name))
            if !name.is_empty()
                && me
                    .active_usernames
                    .iter()
                    .flatten()
                    .any(|alias| alias.eq_ignore_ascii_case(&name)) =>
        {
            C::parse(text, &name).ok()
        }
        Err(_) => None,
    }
}

/// Returns a handler that accepts a parsed command `C`.
///
/// Commands may be addressed to the primary username or any active username.
/// Unaddressed commands are accepted even if the primary username is absent.
///
/// The handler first calls [`BotCommands::parse`] with the primary username,
/// or an empty string if none is set. It retries only when parsing returns
/// [`ParseError::WrongBotName`] with a nonempty name matching an active alias
/// (ASCII case-insensitively). The retry passes that name to the parser.
///
///
/// A call to this function is the same as `dptree::entry().filter_command()`.
///
/// See [`HandlerExt::filter_command`].
///
/// ## Dependency requirements
///
///  - [`crate::types::Message`]
///  - [`crate::types::Me`]
#[must_use]
pub fn filter_command<C, Output>() -> Handler<'static, Output, DpHandlerDescription>
where
    C: BotCommands + Send + Sync + 'static,
    Output: Send + Sync + 'static,
{
    dptree::filter_map(move |message: Message, me: Me| {
        let text = message.text().or_else(|| message.caption())?;
        parse_for_me::<C>(text, &me)
    })
}

/// Returns a handler that accepts a parsed command `C` if the command
/// contains a bot mention, for example `/start@my_bot`.
///
/// Both the primary username and active usernames are accepted.
///
/// This uses the same primary-username and alias attempts as
/// [`filter_command()`]. Only after one of those attempts succeeds does it call
/// [`BotCommands::parse`] once more with an empty username. An addressed
/// command is accepted if that final call fails. Implementations must not
/// assume a single call per update.
///
///
/// A call to this function is the same as
/// `dptree::entry().filter_mention_command()`.
///
/// See [`HandlerExt::filter_mention_command`].
///
/// ## Dependency requirements
///
///  - [`crate::types::Message`]
///  - [`crate::types::Me`]
#[must_use]
pub fn filter_mention_command<C, Output>() -> Handler<'static, Output, DpHandlerDescription>
where
    C: BotCommands + Send + Sync + 'static,
    Output: Send + Sync + 'static,
{
    dptree::filter_map(move |message: Message, me: Me| {
        let text = message.text().or_else(|| message.caption())?;
        let command = parse_for_me::<C>(text, &me)?;
        // Preserve the BotCommands contract for custom parsers: the command
        // must parse with a known username but not without one.
        if C::parse(text, "").is_ok() {
            return None;
        }
        Some(command)
    })
}

#[cfg(test)]
#[cfg(feature = "macros")]
mod tests {
    use crate::{dispatching::UpdateFilterExt, utils::command::BotCommands};
    use chrono::DateTime;
    use dptree::deps;
    use teloxide_core::types::{
        Chat, ChatId, ChatKind, ChatPrivate, LinkPreviewOptions, Me, MediaKind, MediaText, Message,
        MessageCommon, MessageId, MessageKind, Update, UpdateId, UpdateKind, User, UserId,
    };

    use super::{parse_for_me, HandlerExt};

    #[derive(BotCommands, Clone)]
    #[command(rename_rule = "lowercase")]
    enum Cmd {
        Test,
    }

    fn make_update(text: String) -> Update {
        let timestamp = 1_569_518_829;
        let date = DateTime::from_timestamp(timestamp, 0).unwrap();
        Update {
            id: UpdateId(326_170_274),
            kind: UpdateKind::Message(
                Message::try_from_parts_with_limit(
                    teloxide_core::types::MessageParts {
                        via_bot: None,
                        id: MessageId(5042),
                        thread_id: None,
                        from: Some(User {
                            id: UserId(109_998_024),
                            is_bot: false,
                            first_name: String::from("Laster"),
                            last_name: None,
                            username: Some(String::from("laster_alex")),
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
                            id: ChatId(109_998_024),
                            kind: ChatKind::Private(ChatPrivate {
                                username: Some(String::from("Laster")),
                                first_name: Some(String::from("laster_alex")),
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
                                text,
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
                    },
                    std::num::NonZeroUsize::MIN,
                )
                .unwrap(),
            ),
        }
    }

    fn make_me() -> Me {
        Me {
            user: User {
                id: UserId(42),
                is_bot: true,
                first_name: "First".to_owned(),
                last_name: None,
                username: Some("SomethingSomethingBot".to_owned()),
                language_code: None,
                is_premium: false,
                added_to_attachment_menu: false,
            },
            can_join_groups: false,
            can_read_all_group_messages: false,
            supports_inline_queries: false,
            active_usernames: None,
            inline_query_placeholder: None,
            needs_inline_query_location: false,
            can_connect_to_business: false,
            supports_guest_queries: false,
            supports_join_request_queries: false,
            has_topics_enabled: false,
            allows_users_to_create_topics: false,
            has_topic_sidebar: false,
            can_manage_bots: false,
            has_main_web_app: false,
        }
    }

    #[tokio::test]
    async fn test_filter_command() {
        let h = dptree::entry()
            .branch(Update::filter_message().filter_command::<Cmd>().endpoint(|| async {}));
        let me = make_me();

        let update = make_update("/test@".to_owned() + me.username());
        let result = h.dispatch(deps![update, me.clone()]).await;
        assert!(result.is_break());

        let update = make_update("/test@".to_owned() + "SomeOtherBot");
        let result = h.dispatch(deps![update, me.clone()]).await;
        assert!(result.is_continue());

        let update = make_update("/test".to_owned());
        let result = h.dispatch(deps![update, me.clone()]).await;
        assert!(result.is_break());
    }

    #[tokio::test]
    async fn test_filter_mention_command() {
        let h = dptree::entry()
            .branch(Update::filter_message().filter_mention_command::<Cmd>().endpoint(|| async {}));
        let me = make_me();

        let update = make_update("/test@".to_owned() + me.username());
        let result = h.dispatch(deps![update, me.clone()]).await;
        assert!(result.is_break());

        let update = make_update("/test@".to_owned() + "SomeOtherBot");
        let result = h.dispatch(deps![update, me.clone()]).await;
        assert!(result.is_continue());

        let update = make_update("/test".to_owned());
        let result = h.dispatch(deps![update, me.clone()]).await;
        assert!(result.is_continue());
    }

    #[tokio::test]
    async fn command_filters_accept_active_usernames_and_missing_primary() {
        let regular = dptree::entry()
            .branch(Update::filter_message().filter_command::<Cmd>().endpoint(|| async {}));
        let mention = dptree::entry()
            .branch(Update::filter_message().filter_mention_command::<Cmd>().endpoint(|| async {}));
        let mut me = make_me();
        me.active_usernames = Some(vec!["Alias_Bot".to_owned(), "SecondBot".to_owned()]);

        for primary in [Some("SomethingSomethingBot".to_owned()), None] {
            me.user.username = primary;
            let has_primary = me.user.username.is_some();
            for (text, regular_expected, mention_expected) in [
                ("/test", true, false),
                ("/test@alias_bot", true, true),
                ("/test@SECONDBOT", true, true),
                ("/test@somethingsomethingbot", has_primary, has_primary),
                ("/test@OtherBot", false, false),
                ("/test@", false, false),
                ("/test@Alias_Bot@OtherBot", false, false),
                ("/unknown@Alias_Bot", false, false),
                ("ordinary text", false, false),
            ] {
                let update = make_update(text.to_owned());
                assert_eq!(
                    regular.dispatch(deps![update.clone(), me.clone()]).await.is_break(),
                    regular_expected,
                    "regular: {text}, primary={:?}",
                    me.user.username,
                );
                assert_eq!(
                    mention.dispatch(deps![update, me.clone()]).await.is_break(),
                    mention_expected,
                    "mention: {text}, primary={:?}",
                    me.user.username,
                );
            }
        }

        me.active_usernames = None;
        for (text, expected) in [("/test", true), ("/test@Alias_Bot", false), ("/test@", false)] {
            let update = make_update(text.to_owned());
            assert_eq!(
                regular.dispatch(deps![update.clone(), me.clone()]).await.is_break(),
                expected,
            );
            assert!(mention.dispatch(deps![update, me.clone()]).await.is_continue());
        }
    }

    #[derive(BotCommands, Clone, Debug, PartialEq)]
    #[command(rename_rule = "lowercase", prefix = "!", command_separator = "|")]
    enum CustomCommand {
        Echo(String),
    }

    #[test]
    fn active_username_resolution_respects_custom_command_grammar() {
        let mut me = make_me();
        me.active_usernames = Some(vec!["Alias_Bot".to_owned()]);
        for text in ["!echo@alias_bot|hello@world", "!echo|hello@world"] {
            assert_eq!(
                parse_for_me::<CustomCommand>(text, &me),
                Some(CustomCommand::Echo("hello@world".to_owned())),
            );
        }
        assert_eq!(parse_for_me::<CustomCommand>("!echo@other|hello", &me), None);
    }

    thread_local! {
        static PARSER_CALLS: std::cell::RefCell<Vec<String>> = const {
            std::cell::RefCell::new(Vec::new())
        };
    }

    struct CountingCommand;

    impl BotCommands for CountingCommand {
        fn parse(text: &str, username: &str) -> Result<Self, crate::utils::command::ParseError> {
            PARSER_CALLS.with_borrow_mut(|calls| calls.push(username.to_owned()));
            CustomCommand::parse(text, username).map(|_| Self)
        }

        fn descriptions() -> crate::utils::command::CommandDescriptions<'static> {
            CustomCommand::descriptions()
        }

        fn bot_commands() -> Vec<teloxide_core::types::BotCommand> {
            CustomCommand::bot_commands()
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn command_filters_call_custom_parser_only_as_needed() {
        let regular = dptree::entry().branch(
            Update::filter_message().filter_command::<CountingCommand>().endpoint(|| async {}),
        );
        let mention = dptree::entry().branch(
            Update::filter_message()
                .filter_mention_command::<CountingCommand>()
                .endpoint(|| async {}),
        );
        let mut me = make_me();
        me.active_usernames = Some(vec!["Alias_Bot".to_owned()]);
        let primary = me.user.username.as_deref().unwrap().to_owned();
        let primary = primary.as_str();

        for (username, text, regular_accepts, mention_accepts, regular_calls, mention_calls) in [
            (primary, "ordinary text", false, false, &[primary][..], &[primary][..]),
            (primary, "!echo|hello@world", true, false, &[primary][..], &[primary, ""][..]),
            (
                primary,
                "!echo@SomethingSomethingBot|hi",
                true,
                true,
                &[primary][..],
                &[primary, ""][..],
            ),
            (
                primary,
                "!echo@alias_bot|hi",
                true,
                true,
                &[primary, "alias_bot"][..],
                &[primary, "alias_bot", ""][..],
            ),
            (primary, "!echo@OtherBot|hi", false, false, &[primary][..], &[primary][..]),
            ("", "ordinary text", false, false, &[""][..], &[""][..]),
            ("", "!echo|hi", true, false, &[""][..], &["", ""][..]),
            (
                "",
                "!echo@alias_bot|hi",
                true,
                true,
                &["", "alias_bot"][..],
                &["", "alias_bot", ""][..],
            ),
            ("", "!echo@OtherBot|hi", false, false, &[""][..], &[""][..]),
        ] {
            me.user.username = (!username.is_empty()).then(|| username.to_owned());
            let update = make_update(text.to_owned());
            for (filter, accepts, expected_calls) in [
                (&regular, regular_accepts, regular_calls),
                (&mention, mention_accepts, mention_calls),
            ] {
                assert_eq!(
                    filter.dispatch(deps![update.clone(), me.clone()]).await.is_break(),
                    accepts,
                    "routing for {text:?} with username {username:?}"
                );
                let calls = PARSER_CALLS.with_borrow_mut(std::mem::take);
                assert_eq!(calls, expected_calls, "calls for {text:?} with username {username:?}");
            }
        }
    }
}
