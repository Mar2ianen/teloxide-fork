//! Times owned vs borrowed `TransactionPartnerUserKind` accessors on a
//! nonempty paid-media payment (media vector + payload string clones).

use std::{hint::black_box, time::Instant};

use teloxide_core::types::{
    PaidMedia, TransactionPartnerUserKind, TransactionPartnerUserPaidMediaPayment,
};

fn main() {
    let media: Vec<PaidMedia> = (0..8)
        .map(|_| {
            serde_json::from_value(serde_json::json!({"type":"photo","photo":[{"file_id":"file-id","file_unique_id":"uniq","width":1,"height":1}]})).unwrap()
        })
        .collect();
    let kind =
        TransactionPartnerUserKind::PaidMediaPayment(TransactionPartnerUserPaidMediaPayment {
            affiliate: None,
            paid_media: Some(media),
            paid_media_payload: Some("payload".repeat(64)),
        });

    const ITERATIONS: u32 = 200_000;

    let start = Instant::now();
    for _ in 0..ITERATIONS {
        black_box(kind.paid_media_payment());
    }
    let owned = start.elapsed();

    let start = Instant::now();
    for _ in 0..ITERATIONS {
        black_box(kind.paid_media_payment_ref());
    }
    let borrowed = start.elapsed();

    println!("owned clone:    {owned:?} for {ITERATIONS} iterations");
    println!("borrowed ref:   {borrowed:?} for {ITERATIONS} iterations");
}
