#![no_main]

use libfuzzer_sys::fuzz_target;
use teloxide_core::types::{CallbackQuery, Message, StoredUpdate, Update, WriteAccessAllowed};

fuzz_target!(|data: &[u8]| {
    // All Bot API data is untrusted. Invalid JSON must produce an error,
    // never an unwind or out-of-bounds access.
    let _ = serde_json::from_slice::<Update>(data);
    if let Ok(stored) = serde_json::from_slice::<StoredUpdate>(data) {
        let encoded =
            serde_json::to_vec(&stored).expect("a successfully decoded StoredUpdate must serialize");
        let decoded = serde_json::from_slice::<StoredUpdate>(&encoded)
            .expect("serialized StoredUpdate must decode again");
        assert_eq!(decoded, stored);
    }
    if let Ok(message) = serde_json::from_slice::<Message>(data) {
        // Successful decoding also promises a semantic serde roundtrip.
        let encoded = serde_json::to_vec(&message)
            .expect("a successfully decoded Message must serialize");
        let decoded = serde_json::from_slice::<Message>(&encoded)
            .expect("serialized Message must decode again");
        assert_eq!(decoded, message);
    }
    let _ = serde_json::from_slice::<CallbackQuery>(data);
    let _ = serde_json::from_slice::<WriteAccessAllowed>(data);
});
