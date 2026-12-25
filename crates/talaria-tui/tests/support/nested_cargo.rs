//! Running cargo from inside a test.

use std::process::Command;

/// The cargo that runs this test, without what it says about the package under test.
///
/// Cargo describes the package in the environment of its tests. A build script that watches one
/// of those variables, such as the one of `ring`, would see it change and build its crate, and
/// everything above it, a second time.
///
/// Ask it for an example with `--workspace`, not with `-p`. Cargo picks the features of the
/// dependencies for the packages it is asked for, so `-p` compiles many of them once more in a
/// form that the build of the workspace's tests has not made. For a binary it makes no difference.
pub fn cargo() -> Command {
    let mut command = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    for (key, _) in std::env::vars_os() {
        if key.to_str().is_some_and(describes_the_package) {
            command.env_remove(key);
        }
    }
    command
}

fn describes_the_package(key: &str) -> bool {
    key.starts_with("CARGO_PKG_")
        || key.starts_with("CARGO_BIN_")
        || key.starts_with("CARGO_MANIFEST_")
        || matches!(
            key,
            "CARGO_CRATE_NAME" | "CARGO_PRIMARY_PACKAGE" | "OUT_DIR"
        )
}
