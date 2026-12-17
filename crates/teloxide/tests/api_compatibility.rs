use std::sync::{Arc, Mutex};

use futures::future::BoxFuture;
use telorite::{
    dispatching::{dialogue::GetChatId, Dispatcher, UpdateFilterExt},
    dptree,
    error_handlers::{ErrorHandler, OnError},
    types::{ChatId, Update},
    Bot,
};

// This downstream implementation must continue to compile with the original,
// implicitly Sized handler type parameter.
struct Existing(i32);

impl OnError<i32> for Existing {
    fn on_error<'a, Eh>(self, eh: Arc<Eh>) -> BoxFuture<'a, ()>
    where
        Self: 'a,
        Eh: ErrorHandler<i32> + Send + Sync,
        Arc<Eh>: 'a,
    {
        eh.handle_error(self.0)
    }
}

#[tokio::test]
async fn erased_handler_works_for_old_implementations_and_dispatcher() {
    let observed = Arc::new(Mutex::new(Vec::new()));
    let output = Arc::clone(&observed);
    let concrete = Arc::new(move |error: i32| {
        let output = Arc::clone(&output);
        async move { output.lock().unwrap().push(error) }
    });
    Existing(1).on_error(Arc::clone(&concrete)).await;
    let erased: Arc<dyn ErrorHandler<i32> + Send + Sync> = concrete;
    let _dispatcher = Dispatcher::builder(
        Bot::new("not-a-real-token"),
        Update::filter_message().chain(dptree::endpoint(|| async { Ok::<(), i32>(()) })),
    )
    .error_handler(Arc::clone(&erased));

    Existing(2).on_error_dyn(Arc::clone(&erased)).await;
    Result::<(), _>::Ok(()).on_error_dyn(Arc::clone(&erased)).await;
    Result::<(), _>::Err(3).on_error_dyn(erased).await;
    assert_eq!(*observed.lock().unwrap(), [1, 2, 3]);
}

#[test]
fn business_chat_accessor_does_not_shadow_dialogue_identity() {
    for (wire, expected) in [(42_u64, Some(ChatId(42))), (i64::MAX as u64 + 1, None)] {
        let update: Update = serde_json::from_value(serde_json::json!({
            "update_id": 1,
            "business_connection": {
                "id": "business", "user": {"id": 42, "is_bot": false, "first_name": "owner"},
                "user_chat_id": wire, "date": 1, "is_enabled": true
            }
        }))
        .unwrap();
        assert_eq!(update.chat_id_with_business(), expected);
        assert!(update.chat().is_none());
        assert_eq!(update.chat_id(), None);
        assert_eq!(GetChatId::chat_id(&update), None);
    }
    let ordinary: Update = serde_json::from_value(serde_json::json!({
        "update_id": 2, "message": {
            "message_id": 7, "date": 1, "text": "ordinary",
            "chat": {"id": 42, "type": "private", "first_name": "owner"}
        }
    }))
    .unwrap();
    assert_eq!(ordinary.chat_id(), Some(ChatId(42)));
    assert_eq!(ordinary.chat_id_with_business(), ordinary.chat_id());
}
