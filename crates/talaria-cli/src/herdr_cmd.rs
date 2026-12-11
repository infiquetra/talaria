//! Retired legacy Herdr CLI stub.
//!
//! Pre-`hc` `herdr agent list` and `herdr agent get` subprocess polling was retired.
//! This command starts no subprocess and points callers directly to `hc ls --json`.

pub fn run(args: &[String]) -> u8 {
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
