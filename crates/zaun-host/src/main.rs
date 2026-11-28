//! The `zaun-host` daemon: see `zaun-host help` and `docs/community-protocol/hosting.md`.

use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = Vec::new();
    for arg in std::env::args_os().skip(1) {
        match arg.into_string() {
            Ok(a) => args.push(a),
            Err(_) => {
                eprintln!("zaun-host: arguments must be valid UTF-8");
                return ExitCode::from(2);
            }
        }
    }
    zaun_host::cli::main_with(&args)
}
