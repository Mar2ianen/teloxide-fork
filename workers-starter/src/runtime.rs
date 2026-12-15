use std::{rc::Rc, time::Duration};

use serde::Serialize;
use tokio::{
    sync::{mpsc, oneshot},
    task::{self, LocalSet},
    time::{sleep, timeout},
};

#[derive(Debug, Serialize)]
pub struct RuntimeEvidence {
    pub spawned: u8,
    pub local: u8,
    pub received: [u8; 2],
    pub cancelled: bool,
    pub timed_out: bool,
}

pub async fn exercise() -> Result<RuntimeEvidence, task::JoinError> {
    let (sender, mut receiver) = mpsc::channel(1);
    let task = task::spawn(async move {
        // A bounded channel with two sends makes both tasks take turns.
        sender.send(7_u8).await.expect("receiver retained");
        sleep(Duration::from_millis(5)).await;
        sender.send(9_u8).await.expect("receiver retained");
        16
    });
    let local = LocalSet::new()
        .run_until(async {
            let value = Rc::new(23_u8);
            task::spawn_local(async move {
                task::yield_now().await;
                *value
            })
            .await
        })
        .await?;
    let received = [
        receiver.recv().await.expect("first send completed"),
        receiver.recv().await.expect("second send completed"),
    ];
    let spawned = task.await?;

    let (started_tx, started_rx) = oneshot::channel();
    let pending = task::spawn(async move {
        let _ = started_tx.send(());
        std::future::pending::<()>().await;
    });
    started_rx.await.expect("pending task entered");
    pending.abort();
    let cancelled = pending.await.is_err_and(|error| error.is_cancelled());
    let timed_out = timeout(Duration::from_millis(5), std::future::pending::<()>())
        .await
        .is_err();
    Ok(RuntimeEvidence { spawned, local, received, cancelled, timed_out })
}
