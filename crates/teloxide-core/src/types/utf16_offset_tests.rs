use super::utf16_offset::{byte_offset_in, byte_range_in};

fn oracle_offset(boundaries: &[(usize, usize)], utf16: usize) -> Option<usize> {
    boundaries.iter().find(|(unit, _)| *unit == utf16).map(|(_, byte)| *byte)
}

#[test]
fn helpers_match_sorted_table_contract() {
    const CHILD_PROCESS: &str = "TELOXIDE_UTF16_OFFSET_HELPER_CHILD";
    if std::env::var_os(CHILD_PROCESS).is_some() {
        let boundaries = [(3, 0), (5, 1), (8, 3), (12, 4), (20, 7)];

        for utf16 in 0usize..=21 {
            assert_eq!(byte_offset_in(&boundaries, utf16), oracle_offset(&boundaries, utf16));
        }
        assert_eq!(byte_offset_in(&boundaries, usize::MAX), None);

        for offset in 0usize..=21 {
            for length in 0..=5 {
                let expected = if length == 0 {
                    None
                } else {
                    offset.checked_add(length).and_then(|end| {
                        oracle_offset(&boundaries, offset).zip(oracle_offset(&boundaries, end))
                    })
                };
                assert_eq!(byte_range_in(&boundaries, offset, length), expected);
            }
        }
        assert_eq!(byte_range_in(&boundaries, usize::MAX, 1), None);
        return;
    }

    // A broken binary-search update can loop forever. Run the lookup cases in
    // a child so mutation tests can report a bounded failure.
    use std::{
        process::{Command, Stdio},
        thread,
        time::{Duration, Instant},
    };

    let test_binary = std::env::current_exe().expect("current test binary");
    let mut child = Command::new(test_binary)
        .arg("--exact")
        .arg("types::utf16_offset_tests::helpers_match_sorted_table_contract")
        .env(CHILD_PROCESS, "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn bounded helper test");
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                assert!(status.success(), "UTF-16 helper child failed: {status}");
                break;
            }
            Ok(None) if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(10));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("UTF-16 helper child did not terminate within two seconds");
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("failed to wait for UTF-16 helper child: {error}");
            }
        }
    }
}
