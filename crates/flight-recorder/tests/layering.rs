#[test]
fn flight_recorder_has_no_talaria_crate_dependencies() {
    let output = std::process::Command::new(env!("CARGO"))
        .args([
            "tree",
            "--locked",
            "-p",
            "flight-recorder",
            "--all-features",
            "--target",
            "all",
            "-e",
            "normal,build",
            "--prefix",
            "none",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    for line in String::from_utf8(output.stdout).unwrap().lines().skip(1) {
        let name = line.split_whitespace().next().unwrap();
        assert!(
            !name.starts_with("talaria-")
                && !name.starts_with("hermes-")
                && !matches!(name, "ratatui" | "crossterm"),
            "{line}"
        );
    }
}
