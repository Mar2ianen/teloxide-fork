use std::path::{Path, PathBuf};
use tba_dom_ir::{
    build_ir, diff_against_golden, ir_to_bytes, lowering_checks, sha256_hex, validate_ir,
    Diagnostic, PINNED_HTML_SHA256,
};

fn fail(diags: &[Diagnostic]) -> ! {
    for d in diags {
        eprintln!("{} {}: {}", d.code, d.path, d.message);
    }
    std::process::exit(1)
}

fn read_html(path: &Path) -> String {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    let hash = sha256_hex(&bytes);
    if hash != PINNED_HTML_SHA256 {
        fail(&[Diagnostic {
            code: "E_INPUT_HASH",
            path: path.display().to_string(),
            message: format!("HTML SHA-256 {hash} != pinned {PINNED_HTML_SHA256}"),
        }]);
    }
    String::from_utf8(bytes).expect("frozen HTML is UTF-8")
}

fn parse_html(html: &str) -> tba_parser::Parsed {
    tba_parser::get(html).unwrap_or_else(|e| {
        fail(&[Diagnostic {
            code: "E_PROVIDER_PARSE",
            path: String::new(),
            message: e.to_string(),
        }])
    })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("emit") if args.len() == 3 => {
            let html_path = PathBuf::from(&args[1]);
            let html = read_html(&html_path);
            let ir = build_ir(&parse_html(&html), &sha256_hex(html.as_bytes()))
                .unwrap_or_else(|d| fail(std::slice::from_ref(&d)));
            let (errors, _warnings) = validate_ir(&ir);
            if !errors.is_empty() {
                fail(&errors);
            }
            std::fs::write(&args[2], ir_to_bytes(&ir)).expect("write IR");
            println!("wrote {}", args[2]);
        }
        Some("check") if args.len() == 3 || args.len() == 4 => {
            let html_path = PathBuf::from(&args[1]);
            let html = read_html(&html_path);
            let parsed = parse_html(&html);
            // Determinism: two independent builds must be byte-identical.
            let ir1 = build_ir(&parsed, &sha256_hex(html.as_bytes()))
                .unwrap_or_else(|d| fail(std::slice::from_ref(&d)));
            let parsed2 = parse_html(&html);
            let ir2 = build_ir(&parsed2, &sha256_hex(html.as_bytes()))
                .unwrap_or_else(|d| fail(std::slice::from_ref(&d)));
            if ir_to_bytes(&ir1) != ir_to_bytes(&ir2) {
                fail(&[Diagnostic {
                    code: "E_IR_NONDETERMINISTIC",
                    path: String::new(),
                    message: "two builds over the same input differ".into(),
                }]);
            }
            let (errors, warnings) = validate_ir(&ir1);
            for w in &warnings {
                eprintln!("{} {}: {}", w.code, w.path, w.message);
            }
            if !errors.is_empty() {
                fail(&errors);
            }
            let golden_text = std::fs::read_to_string(&args[2]).expect("read golden IR");
            let golden: serde_json::Value =
                serde_json::from_str(&golden_text).expect("golden IR parses");
            let drift = diff_against_golden(&ir1, &golden);
            if !drift.is_empty() {
                fail(&drift);
            }
            if let Some(root) = args.get(3) {
                let tool_dir = Path::new(&args[2]).parent().unwrap_or(Path::new("."));
                let mirror_errors =
                    tba_dom_ir::mirror::mirror_checks(&ir1, Path::new(root), tool_dir);
                if !mirror_errors.is_empty() {
                    // Print pinned counts for context, then fail with diagnostics.
                    fail(&mirror_errors);
                }
                let (errors, warnings) = lowering_checks(&ir1, Path::new(root));
                for w in &warnings {
                    eprintln!("{} {}: {}", w.code, w.path, w.message);
                }
                if !errors.is_empty() {
                    fail(&errors);
                }
            }
            let objects = ir1["objects"].as_array().map(Vec::len).unwrap_or(0);
            let methods = ir1["methods"].as_array().map(Vec::len).unwrap_or(0);
            println!(
                "DOM IR check passed: {objects} objects, {methods} methods, {} unsupported-form warnings",
                warnings.len()
            );
        }
        Some("emit-ron") if args.len() == 4 => {
            let html = read_html(&PathBuf::from(&args[1]));
            let ir = build_ir(&parse_html(&html), &sha256_hex(html.as_bytes()))
                .unwrap_or_else(|d| fail(std::slice::from_ref(&d)));
            let tool_dir = Path::new(&args[2]);
            let overrides = tba_dom_ir::candidate::overrides_from(tool_dir)
                .unwrap_or_else(|d| fail(std::slice::from_ref(&d)));
            let candidate = tba_dom_ir::candidate::generate(&ir, &overrides)
                .unwrap_or_else(|d| fail(std::slice::from_ref(&d)));
            let config = ron::ser::PrettyConfig::new()
                .extensions(ron::extensions::Extensions::IMPLICIT_SOME);
            let text = ron::ser::to_string_pretty(&candidate, config).expect("serialize candidate");
            std::fs::write(&args[3], text).expect("write candidate RON");
            println!("wrote candidate {}", args[3]);
        }
        Some("ron-diff") if args.len() == 4 => {
            let errors = tba_dom_ir::candidate::check_candidate_diff(
                Path::new(&args[1]),
                Path::new(&args[2]),
                Path::new(&args[3]),
            );
            if !errors.is_empty() {
                fail(&errors);
            }
            println!("candidate RON diff matches pinned residual categories");
        }
        Some("ron-pin") if args.len() == 4 => {
            tba_dom_ir::candidate::emit_candidate_drift_pin(
                Path::new(&args[1]),
                Path::new(&args[2]),
                Path::new(&args[3]),
            )
            .unwrap_or_else(|d| fail(std::slice::from_ref(&d)));
            println!("candidate drift pin written to {}", args[3]);
        }
        Some("drift") if args.len() == 4 => {
            // Regenerate pinned drift files (review the diff deliberately).
            let html_path = PathBuf::from(&args[1]);
            let html = read_html(&html_path);
            let ir = build_ir(&parse_html(&html), &sha256_hex(html.as_bytes()))
                .unwrap_or_else(|d| fail(std::slice::from_ref(&d)));
            tba_dom_ir::mirror::emit_drift_pins(&ir, Path::new(&args[2]), Path::new(&args[3]))
                .unwrap_or_else(|d| fail(std::slice::from_ref(&d)));
            println!("drift pins written to {}", args[3]);
        }
        _ => {
            eprintln!(
                "usage:\n  tba-dom-ir emit <pinned.html> <out.json>\n  \
                 tba-dom-ir check <pinned.html> <expected-ir.json> [teloxide-root]\n  \
                 tba-dom-ir drift <pinned.html> <teloxide-root> <tool-dir>\n  \
                 tba-dom-ir emit-ron <pinned.html> <tool-dir> <out.ron>\n  \
                 tba-dom-ir ron-diff <candidate.ron> <teloxide-root> <tool-dir>\n  \
                 tba-dom-ir ron-pin <candidate.ron> <teloxide-root> <tool-dir>"
            );
            std::process::exit(2);
        }
    }
}
