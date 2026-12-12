use std::{
    panic::{self, AssertUnwindSafe},
    sync::{Arc, Mutex},
    time::Duration,
};
use teloxide::{update_listeners::Polling, Bot};

#[test]
fn invalid_polling_timeout_reports_the_public_call_site() {
    // This is the only test in its integration-test process: no concurrent test
    // can observe or replace the process-wide panic hook.
    let locations = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&locations);
    let previous_hook = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        if let Some(location) = info.location() {
            recorded.lock().unwrap().push((location.file().to_owned(), location.line()));
        }
    }));

    let invalid = Duration::from_secs(u64::from(u32::MAX) + 1);
    let mut setter_line = 0;
    let setter = panic::catch_unwind(AssertUnwindSafe(|| {
        let builder = Polling::builder(Bot::new("TOKEN"));
        setter_line = line!() + 1;
        let _ = builder.timeout(invalid);
    }));

    let mut build_line = 0;
    let build = panic::catch_unwind(AssertUnwindSafe(|| {
        let mut builder = Polling::builder(Bot::new("TOKEN"));
        builder.timeout = Some(invalid);
        build_line = line!() + 1;
        let _ = builder.build();
    }));
    panic::set_hook(previous_hook);

    assert!(setter.is_err(), "invalid timeout must panic in the setter");
    assert!(build.is_err(), "invalid timeout must panic at build after direct field assignment");
    assert_eq!(
        *locations.lock().unwrap(),
        [(file!().to_owned(), setter_line), (file!().to_owned(), build_line)]
    );
}
