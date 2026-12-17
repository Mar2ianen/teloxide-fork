//! Differential test: production `Scope::new` validity vs the
//! independent Lean spec oracle (`verification/storage/oracle`).
//!
//! The oracle binary path is taken from `TELOXIDE_STORAGE_LEAN_ORACLE`;
//! use the instructions in `verification/storage/README.md`.

use std::{
    io::Write,
    process::{Command, Stdio},
};

use serde::Deserialize;
use teloxide_storage::v2::{Scope, ScopedKey};

/// Fixed edge cases: empty input, every punctuation byte at both
/// edges, length boundaries 127/128/129, non-ASCII and control bytes.
fn fixed_cases() -> Vec<String> {
    let mut cases: Vec<String> = [
        "",
        "a",
        "Z",
        "0",
        "_",
        "-",
        ".",
        ":",
        "a_",
        "_a",
        "a-",
        "-a",
        "a.",
        ".a",
        "a:",
        ":a",
        "a_b-c.d:e",
        "A0z9",
        "!",
        "a!",
        "!a",
        " a",
        "a ",
        "a b",
        "é",
        "aé",
        "éa",
        "€",
        "😀",
        "\n",
        "\t",
        "a\nb",
        "\u{7f}",
        "a\u{7f}",
        "\u{0}",
        "a\u{0}b",
        "__",
        "--",
        "..",
        "::",
        "0_",
        "9:",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    for ch in ['a', '_', '-', '.', ':', '!'] {
        cases.push(ch.to_string().repeat(127));
        cases.push(ch.to_string().repeat(128));
        cases.push(ch.to_string().repeat(129));
    }
    cases.push(format!("{}_", "a".repeat(127)));
    cases.push(format!("_{}", "a".repeat(127)));
    cases.push(format!("{}:", "a".repeat(127)));
    cases.push(format!(".{}", "a".repeat(127)));
    cases.push("a".repeat(200));
    // Multibyte byte-length boundaries (bytes != chars): é = 2 bytes,
    // € = 3 bytes, 😀 = 4 bytes. 126/127-byte totals per width below,
    // plus the 128/129-byte totals spelled out per case.
    for (ch, fill) in [('é', 63usize), ('€', 42usize)] {
        cases.push(ch.to_string().repeat(fill)); // 126 bytes
        cases.push(format!("{}a", ch.to_string().repeat(fill))); // 127 bytes
        cases.push(ch.to_string().repeat(fill + 1)); // 128+ bytes
    }
    cases.push("é".repeat(64)); // 128 bytes, non-ASCII: invalid either way
    cases.push(format!("{}_", "é".repeat(63))); // 127 bytes, trailing punct
    cases.push(format!("_{}a", "é".repeat(63))); // 128 bytes, leading punct
    cases.push(format!("{}aaa", "😀".repeat(31))); // 127 bytes
    cases.push("😀".repeat(32)); // 128 bytes
    cases.push(format!("{}:", "😀".repeat(31))); // 125 bytes, trailing punct
    cases
}

/// Every ASCII scalar alone and at both edges of a valid core.
fn ascii_sweep_cases() -> Vec<String> {
    let mut cases = Vec::with_capacity(128 * 3);
    for code in 0u8..=0x7f {
        let ch = char::from(code);
        cases.push(ch.to_string());
        cases.push(format!("{ch}a"));
        cases.push(format!("a{ch}"));
    }
    cases
}

/// Exhaustive short strings over a three-symbol alphabet.
fn exhaustive_short_cases() -> Vec<String> {
    let alphabet = ['a', '_', '!'];
    let mut cases = vec![String::new()];
    let mut current = vec![String::new()];
    for _ in 0..3 {
        let mut next = Vec::new();
        for prefix in &current {
            for ch in alphabet {
                let mut s = prefix.clone();
                s.push(ch);
                next.push(s);
            }
        }
        cases.extend(next.iter().cloned());
        current = next;
    }
    cases
}

/// Deterministic pseudo-random cases (LCG) over a mixed alphabet
/// including multibyte scalars and control characters.
fn generated_cases(count: usize, seed: u64) -> Vec<String> {
    const ALPHABET: &[char] =
        &['a', 'b', 'Z', '0', '9', '_', '-', '.', ':', '!', ' ', 'é', '€', '\n', '\u{7f}'];
    let mut state = seed;
    let mut next = move |modulus: u64| -> usize {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((state >> 33) % modulus) as usize
    };
    let mut cases = Vec::with_capacity(count);
    for _ in 0..count {
        let len = next(141);
        let mut s = String::new();
        for _ in 0..len {
            s.push(ALPHABET[next(ALPHABET.len() as u64)]);
        }
        cases.push(s);
    }
    cases
}

fn oracle_verdicts(cases: &[String], key_mode: bool) -> Vec<bool> {
    let oracle = std::env::var("TELOXIDE_STORAGE_LEAN_ORACLE")
        .expect("TELOXIDE_STORAGE_LEAN_ORACLE must point at the storageOracle binary");
    let mut child = Command::new(&oracle)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("failed to spawn oracle {oracle}: {e}"));
    let mut stdin = child.stdin.take().expect("oracle stdin");
    let output = std::thread::scope(|scope| {
        let writer = scope.spawn(move || -> std::io::Result<()> {
            for case in cases {
                let request = if key_mode {
                    let codepoints = case.chars().map(u32::from).collect::<Vec<_>>();
                    serde_json::json!({ "codepoints": codepoints })
                } else {
                    serde_json::json!({ "bytes": case.as_bytes() })
                };
                writeln!(stdin, "{request}")?;
            }
            Ok(())
        });
        let result = child.wait_with_output().expect("wait oracle");
        let written = writer.join().expect("request writer");
        assert!(result.status.success(), "oracle exited with {}", result.status);
        written.expect("write all oracle requests");
        result
    });

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Verdict {
        valid: bool,
    }

    String::from_utf8(output.stdout)
        .expect("oracle stdout must be UTF-8")
        .lines()
        .map(|line| {
            serde_json::from_str::<Verdict>(line)
                .unwrap_or_else(|error| panic!("malformed oracle response {line:?}: {error}"))
                .valid
        })
        .collect()
}

#[test]
#[ignore = "requires the Lean storage oracle binary (TELOXIDE_STORAGE_LEAN_ORACLE)"]
fn scope_validity_matches_lean_oracle() {
    let mut cases = fixed_cases();
    cases.extend(ascii_sweep_cases());
    cases.extend(exhaustive_short_cases());
    cases.extend(generated_cases(2_000, 0x5c09_3e11_7a2b_4d6f));

    let expected = oracle_verdicts(&cases, false);
    assert_eq!(expected.len(), cases.len(), "oracle must answer every case exactly once");

    let mut mismatches: Vec<String> = Vec::new();
    for (index, (case, oracle_valid)) in cases.iter().zip(&expected).enumerate() {
        let production_valid = Scope::new(case).is_ok();
        if production_valid != *oracle_valid {
            mismatches.push(format!(
                "case {index}: bytes={:?} string={case:?} production={production_valid} \
                 oracle={oracle_valid}",
                case.as_bytes()
            ));
        }
    }

    if !mismatches.is_empty() {
        let report = mismatches.join("\n");
        // Preserve a minimized reproducible record under the crate target dir.
        if let Ok(manifest) = std::env::var("CARGO_MANIFEST_DIR") {
            let dir = std::path::Path::new(&manifest).join("target/test-tmp");
            std::fs::create_dir_all(&dir).expect("create failure report dir");
            std::fs::write(dir.join("scope-differential-failures.txt"), format!("{report}\n"))
                .expect("write failure report");
        }
        panic!(
            "scope validity diverged from the Lean oracle in {} case(s):\n{report}",
            mismatches.len()
        );
    }
}

#[test]
#[ignore = "requires the Lean storage oracle binary (TELOXIDE_STORAGE_LEAN_ORACLE)"]
fn scoped_key_validity_matches_lean_oracle() {
    let scope = Scope::new("oracle:keys").unwrap();
    let mut cases = fixed_cases();
    for value in (0x00..=0x20).chain(0x7e..=0xa0) {
        let c = char::from_u32(value).unwrap();
        cases.extend([c.to_string(), format!("a{c}z")]);
    }
    for (c, width) in [('a', 1), ('é', 2), ('€', 3), ('😀', 4)] {
        for bytes in 510..=514 {
            cases.push(format!(
                "{}{}",
                c.to_string().repeat(bytes / width),
                "a".repeat(bytes % width)
            ));
        }
    }
    // Ordinary format/separator characters are not Unicode Cc controls.
    cases.extend(["\u{200d}", "\u{2028}", "\u{2029}", "\u{feff}", "a:b/c"].map(str::to_owned));
    cases.extend(generated_cases(2_000, 0x2267_3731_772f_781d));
    let expected = oracle_verdicts(&cases, true);
    assert_eq!(expected.len(), cases.len(), "oracle must answer every case exactly once");
    for (index, (case, expected)) in cases.iter().zip(expected).enumerate() {
        let actual = ScopedKey::new(scope.clone(), case);
        assert_eq!(actual.is_ok(), expected, "case {index}: {case:?}");
        if let Ok(key) = actual {
            assert_eq!(key.scope(), &scope);
            assert_eq!(key.key(), case);
        }
    }
}
