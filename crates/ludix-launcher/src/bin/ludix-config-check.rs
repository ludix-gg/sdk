//! `ludix-config-check <launcher.config.json>`: the core's own start-up check of a baked config
//! (`BakedConfig::check`, including launch-option pattern compilation), for build scripts. A config
//! this refuses would make the launcher exit at start on every player's PC.
//!
//! Exit 0: the config is valid. Exit 1: every problem is printed on stdout as one line,
//! `<pointer>: <message>` (a JSON pointer into the file; whitespace in the message collapsed). Exit 2: bad usage or an unreadable file.

use ludix_launcher::spec::BakedConfig;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [path] = args.as_slice() else {
        eprintln!("usage: ludix-config-check <launcher.config.json>");
        return ExitCode::from(2);
    };
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!(
                "ludix-config-check: cannot read {}: {e}",
                path.to_string_lossy()
            );
            return ExitCode::from(2);
        }
    };
    match BakedConfig::check(&text) {
        Ok(_) => ExitCode::SUCCESS,
        Err(issues) => {
            for issue in issues {
                // One line per problem: regex errors span several lines.
                println!(
                    "{}",
                    issue
                        .to_string()
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                );
            }
            ExitCode::from(1)
        }
    }
}
