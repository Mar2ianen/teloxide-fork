use std::{path::PathBuf, process::ExitCode};

use teloxide_tba_backend_parity::{checkout_root, differences, generate, stage};

fn run(args: &[std::ffi::OsString]) -> Result<u8, String> {
    let target: Option<PathBuf> = match args {
        [flag] if flag == "--check" => None,
        [flag, path] if flag == "--stage" => Some(path.into()),
        _ => {
            return Err("usage: cargo run --locked --manifest-path \
                        tools/tba-backend-parity/Cargo.toml -- --check | --stage NEW_DIRECTORY"
                .into());
        }
    };
    let root = checkout_root();
    let rustfmt = std::env::var("RUSTFMT").unwrap_or_else(|_| "rustfmt".into());
    let artifacts = generate(&root, &rustfmt)?;
    if let Some(output) = target {
        stage(&output, &artifacts)?;
        println!("staged {} method artifacts at {}", artifacts.len(), output.display());
        return Ok(0);
    }
    let changes = differences(&root, &artifacts)?;
    if changes.is_empty() {
        println!("method generator parity OK ({} files)", artifacts.len());
        Ok(0)
    } else {
        for change in changes {
            eprintln!("{change}");
        }
        Ok(1)
    }
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match std::panic::catch_unwind(|| run(&args)) {
        Ok(Ok(code)) => ExitCode::from(code),
        Ok(Err(message)) => {
            eprintln!("error: {message}");
            ExitCode::from(2)
        }
        Err(_) => {
            eprintln!("error: generator failed; no sources were modified");
            ExitCode::from(2)
        }
    }
}
