#[path = "../../src/runtime.rs"]
mod runtime;

fn main() -> Result<(), tokio::task::JoinError> {
    #[cfg(feature = "multi-thread")]
    let mut builder = tokio::runtime::Builder::new_multi_thread();
    #[cfg(not(feature = "multi-thread"))]
    let mut builder = tokio::runtime::Builder::new_current_thread();

    let runtime = builder.enable_time().build().expect("construct native runtime");
    let result = runtime.block_on(runtime::exercise())?;
    assert_eq!(result.spawned, 16);
    assert_eq!(result.local, 23);
    assert_eq!(result.received, [7, 9]);
    assert!(result.cancelled && result.timed_out);
    println!("native multi-thread={}: {result:?}", cfg!(feature = "multi-thread"));
    Ok(())
}
