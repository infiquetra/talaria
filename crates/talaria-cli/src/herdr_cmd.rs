//! Retired legacy Herdr CLI stub.
//!
//! Pre-`hc` `herdr agent list` and `herdr agent get` subprocess polling was retired.
//! This command starts no subprocess and points callers directly to `hc ls --json`.

use clap::{ColorChoice, Command};

/// What `talaria herdr` shows in help, the shell completions and the manual page: that it is
/// retired. It takes nothing but `--help`.
pub fn command() -> Command {
    Command::new("talaria herdr")
        .about("Retired: use hc ls --json to list Herdr terminals")
        .after_help(
            "Every other use exits 2 and names hc ls --json.\nTalaria seat state is in ~/.talaria/seats/<id>.json.",
        )
        .color(ColorChoice::Never)
}

/// True for the one command line `talaria herdr` still answers: its word and a help flag.
fn asks_for_help(args: &[String]) -> bool {
    matches!(args, [_, flag] if matches!(flag.as_str(), "--help" | "-h"))
}

/// Prints the help a command line asks for and returns the exit code. `None` when the line
/// asks for anything else.
pub fn help(args: &[String]) -> Option<std::process::ExitCode> {
    asks_for_help(args).then(|| run(args).into())
}

pub fn run(args: &[String]) -> u8 {
    if asks_for_help(args) {
        print!("{}", crate::args::rendered_help(command(), &[]));
        return 0;
    }
    if args.len() >= 2
        && args[0] == "herdr"
        && args[1] == "panes"
        && args[2..].len() <= 1
        && args[2..].iter().all(|arg| arg == "--probe")
    {
        eprintln!(
            "talaria herdr panes is retired; legacy Herdr polling was removed. \
             Use `hc ls --json` to inspect terminals and `~/.talaria/seats/<id>.json` for Talaria seat state."
        );
        return 2;
    }
    eprintln!("talaria herdr is retired. Use `hc ls --json` to list Herdr terminals.");
    2
}
