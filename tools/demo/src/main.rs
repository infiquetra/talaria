//! Renders the documentation screenshots from recorded frame fixtures.
//!
//! Each scene starts the local gateway double on one recording from `fixtures/frames/`,
//! runs the real `talaria` binary against it in a pseudo-terminal, and follows the scene's
//! steps. A step names text that must be on the screen; when it is there and the screen has
//! stopped changing, the step types its keys. The screen after the last step becomes an SVG,
//! and the screens after every step become an asciicast.
//!
//! Every screen and both files are searched for private text before anything is written,
//! and an error never repeats what was on the screen.
//!
//! Nothing here waits a fixed time for the screen to be ready. A step that never shows its
//! text fails, naming the scene. A step may also name text that only a late capture shows,
//! such as a countdown that has started; the scene is then run again from the start.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde::Deserialize;

/// How long one read of the terminal waits before the screen is looked at again.
const POLL: Duration = Duration::from_millis(10);
/// The screen has settled when it has held the step's text, unchanged, for this long.
const QUIET: Duration = Duration::from_millis(300);
/// How long a step may take to show its text, unless `--step-limit-ms` says otherwise.
const STEP_LIMIT: Duration = Duration::from_secs(20);
/// How many times a scene is run before a capture that keeps coming too late is a failure.
const TRIES: usize = 3;
/// How long the gateway double may take to print its address.
const GATEWAY_LIMIT: Duration = Duration::from_secs(20);

/// The size of one terminal cell in the SVG, in pixels.
const CELL_W: u32 = 9;
const CELL_H: u32 = 18;
/// Where the text baseline sits inside a cell.
const BASELINE: u32 = 13;
/// The margin around the cells.
const PAD_X: u32 = CELL_W;
const PAD_Y: u32 = CELL_H / 2;
/// Fonts whose glyphs are 0.6 em wide come out at one cell each; `textLength` fits the rest.
const FONT_SIZE: u32 = 15;
const FONT_STACK: &str = "ui-monospace, SFMono-Regular, 'SF Mono', Menlo, Consolas, \
                          'Liberation Mono', 'DejaVu Sans Mono', monospace";
/// The colours of a cell that names none.
const BACKGROUND: Rgb = (0x0d, 0x11, 0x17);
const FOREGROUND: Rgb = (0xe6, 0xed, 0xf3);

/// Seconds between two screens of the asciicast, and how long the last one stays.
const CAST_STEP: f64 = 2.0;
const CAST_HOLD: f64 = 4.0;

/// The remote name the scenes attach to, and the sign-in the seeded credentials belong to.
const REMOTE: &str = "demo";
const SIGN_IN: &str = "demo.0123456789abcdef0123456789abcdef";

/// The settings every scene runs with. They take everything off the screen that depends on
/// the clock, the machine or the release: no moving spinner, no start-up header with the
/// version and the gateway's address, no notification outside the terminal, nothing saved.
const CONFIG: &str = r#"[history]
save = false
[notifications]
bell = []
desktop = []
speech = []
[herdr]
report_state = false
[theme]
mode = "dark"
follow_hermes_skin = false
colors = "truecolor"
[ui]
reduced_motion = true
startup_header = "off"
[fleet]
hot_poll_ms = 10000
cold_poll_ms = 30000
backstop_s = 300
[subagents]
poll_s = 60
tail_poll_ms = 10000
[flight]
mode = "off"
[terminal]
paste_burst = "off"
"#;

const USAGE: &str = "\
Usage: talaria-demo [--check] [--list] [--scene NAME]... [--out DIR]
                    [--scenes DIR] [--fixtures DIR] [--talaria PATH] [--gateway PATH]
                    [--step-limit-ms N]

Renders each scene in tools/demo/scenes to docs/images/NAME.svg and NAME.cast.

  --check            render, write nothing, and fail when a file in --out differs
  --list             print each scene and its fixture, and render nothing
  --scene NAME       render only this scene; may be given more than once
  --out DIR          where the files are written or compared (default docs/images)
  --scenes DIR       where the scene files are (default tools/demo/scenes)
  --fixtures DIR     where the recordings are (default fixtures/frames)
  --talaria PATH     the binary to drive; without it the release binary is built
  --gateway PATH     the gateway double; without it the example is built
  --step-limit-ms N  how long a step may take to show its text (default 20000)
";

type Rgb = (u8, u8, u8);

fn main() -> ExitCode {
    let options = match Options::parse(std::env::args().skip(1)) {
        Ok(Some(options)) => options,
        Ok(None) => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(problem) => {
            eprintln!("talaria-demo: {problem}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(&options) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(problem) => {
            eprintln!("talaria-demo: {problem}");
            ExitCode::from(1)
        }
    }
}

/// The repository this tool was built in.
fn repository() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().unwrap_or(root)
}

#[derive(Debug)]
struct Options {
    check: bool,
    list: bool,
    only: Vec<String>,
    out: PathBuf,
    scenes: PathBuf,
    fixtures: PathBuf,
    talaria: Option<PathBuf>,
    gateway: Option<PathBuf>,
    step_limit: Duration,
}

impl Options {
    /// `None` when the arguments ask for the usage text.
    fn parse(args: impl Iterator<Item = String>) -> Result<Option<Self>, String> {
        let root = repository();
        let mut options = Self {
            check: false,
            list: false,
            only: Vec::new(),
            out: root.join("docs/images"),
            scenes: root.join("tools/demo/scenes"),
            fixtures: root.join("fixtures/frames"),
            talaria: None,
            gateway: None,
            step_limit: STEP_LIMIT,
        };
        let mut args = args;
        while let Some(arg) = args.next() {
            let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value"));
            match arg.as_str() {
                "--check" => options.check = true,
                "--list" => options.list = true,
                "--scene" => options.only.push(value("--scene")?),
                "--out" => options.out = value("--out")?.into(),
                "--scenes" => options.scenes = value("--scenes")?.into(),
                "--fixtures" => options.fixtures = value("--fixtures")?.into(),
                "--talaria" => options.talaria = Some(value("--talaria")?.into()),
                "--gateway" => options.gateway = Some(value("--gateway")?.into()),
                "--step-limit-ms" => {
                    let text = value("--step-limit-ms")?;
                    let millis: u64 = text
                        .parse()
                        .ok()
                        .filter(|millis| *millis > 0)
                        .ok_or_else(|| format!("--step-limit-ms {text} is not a count above 0"))?;
                    options.step_limit = Duration::from_millis(millis);
                }
                "-h" | "--help" => return Ok(None),
                other => return Err(format!("unknown argument {other}")),
            }
        }
        Ok(Some(options))
    }
}

/// Render the scenes. `Ok(false)` means `--check` found a file that differs.
fn run(options: &Options) -> Result<bool, String> {
    let scenes = load_scenes(&options.scenes, &options.fixtures, &options.only)?;
    if options.list {
        for scene in &scenes {
            println!("{}\t{}", scene.name, scene.fixture);
        }
        return Ok(true);
    }
    let (talaria, gateway) = binaries(options)?;
    // Every scene is drawn and searched before any file is written or compared, so one
    // scene that may not be published leaves nothing behind.
    let mut drawn = Vec::new();
    for scene in &scenes {
        let rendered = render_steadily(scene, &talaria, &gateway, options.step_limit)
            .map_err(|problem| format!("scene {}: {problem}", scene.name))?;
        drawn.push((scene, rendered));
    }
    let mut same = true;
    for (scene, rendered) in &drawn {
        for (extension, text) in [("svg", &rendered.svg), ("cast", &rendered.cast)] {
            let path = options.out.join(format!("{}.{extension}", scene.name));
            if options.check {
                let matches = std::fs::read_to_string(&path).is_ok_and(|kept| kept == *text);
                println!(
                    "{} {}",
                    if matches { "same   " } else { "differs" },
                    path.display()
                );
                same &= matches;
            } else {
                std::fs::create_dir_all(&options.out)
                    .and_then(|()| std::fs::write(&path, text))
                    .map_err(|error| format!("{}: {error}", path.display()))?;
                println!("wrote {}", path.display());
            }
        }
    }
    if !same {
        eprintln!(
            "talaria-demo: the rendered scenes differ from the files above. \
             Run the tool without --check and commit what it writes."
        );
    }
    Ok(same)
}

/// The `talaria` binary and the gateway double. Whichever was not named on the command line
/// is built first, so a stale binary is never what gets drawn.
///
/// `talaria` is the release binary, built exactly as `cargo build --release -p talaria-cli`
/// builds it, so that build is reused. The double is test support and is built as the
/// tests build it.
fn binaries(options: &Options) -> Result<(PathBuf, PathBuf), String> {
    let root = repository();
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target"));
    let build = |what: &str, args: &[&str]| {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let mut command = Command::new(cargo);
        command
            .args(["build", "--locked", "--quiet", "--manifest-path"])
            .arg(root.join("Cargo.toml"))
            .args(args);
        // `cargo run` describes this tool's own package in the environment. A build script
        // that watches one of those variables would see it change and build its crate, and
        // everything above it, a second time.
        for (key, _) in std::env::vars_os() {
            if key.to_str().is_some_and(describes_this_package) {
                command.env_remove(key);
            }
        }
        let status = command
            .status()
            .map_err(|error| format!("cargo could not run: {error}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("the build of {what} failed"))
        }
    };
    let talaria = match &options.talaria {
        Some(path) => path.clone(),
        None => {
            build(
                "the release talaria binary",
                &["--release", "-p", "talaria-cli", "--bin", "talaria"],
            )?;
            target.join("release/talaria")
        }
    };
    let gateway = match &options.gateway {
        Some(path) => path.clone(),
        None => {
            build(
                "the gateway double",
                &["-p", "hermes-client", "--example", "mock_gated_gateway"],
            )?;
            target.join("debug/examples/mock_gated_gateway")
        }
    };
    // `talaria` is started in a temporary home of its own, so a path given from the folder
    // the tool is run in is made whole here, before anything changes folder. A program that
    // is not there is named here too, as it was given.
    let whole = |path: PathBuf| {
        if path.is_file() {
            Ok(std::path::absolute(&path).unwrap_or(path))
        } else {
            Err(format!("{} is not a program file", path.display()))
        }
    };
    Ok((whole(talaria)?, whole(gateway)?))
}

/// Whether Cargo set this variable to describe the package it is running, not to configure
/// a build.
fn describes_this_package(key: &str) -> bool {
    key.starts_with("CARGO_PKG_")
        || key.starts_with("CARGO_BIN_EXE_")
        || matches!(
            key,
            "CARGO_MANIFEST_DIR"
                | "CARGO_MANIFEST_PATH"
                | "CARGO_CRATE_NAME"
                | "CARGO_BIN_NAME"
                | "CARGO_PRIMARY_PACKAGE"
                | "CARGO_SBOM_PATH"
                | "OUT_DIR"
        )
}

/// One scene file.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SceneFile {
    /// The recording the gateway double plays back: a file name in `fixtures/frames/`.
    fixture: String,
    cols: u16,
    rows: u16,
    #[serde(rename = "step")]
    steps: Vec<Step>,
}

/// Text to wait for, then keys to send.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    /// Every one of these must be on the screen, each within one row.
    expect: Vec<String>,
    /// Text that is on the screen only when the step was reached too late for a steady
    /// picture, such as a countdown that has started. The scene is then run again.
    #[serde(default)]
    late: Vec<String>,
    /// Text typed once the screen has settled.
    #[serde(default, rename = "type")]
    typed: Option<String>,
    /// Keys pressed after the text, by name.
    #[serde(default)]
    press: Vec<String>,
}

#[derive(Debug)]
struct Scene {
    name: String,
    fixture: String,
    /// Where the recording is, once it is known to be a file inside the fixtures folder.
    recording: PathBuf,
    cols: u16,
    rows: u16,
    steps: Vec<Step>,
}

/// Read the scene files, in name order. `only` keeps the named ones.
fn load_scenes(dir: &Path, fixtures: &Path, only: &[String]) -> Result<Vec<Scene>, String> {
    let entries = std::fs::read_dir(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "toml")
        })
        .collect();
    paths.sort();
    let mut scenes = Vec::new();
    for path in paths {
        let name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or_default()
            .to_string();
        if !only.is_empty() && !only.contains(&name) {
            continue;
        }
        let text = std::fs::read_to_string(&path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let mut scene =
            parse_scene(&name, &text).map_err(|problem| format!("scene {name}: {problem}"))?;
        scene.recording = recording(fixtures, &scene.fixture)
            .map_err(|problem| format!("scene {name}: {problem}"))?;
        scenes.push(scene);
    }
    if let Some(missing) = only
        .iter()
        .find(|name| !scenes.iter().any(|scene| &scene.name == *name))
    {
        return Err(format!("there is no scene named {missing}"));
    }
    if scenes.is_empty() {
        return Err(format!("{} holds no scene", dir.display()));
    }
    Ok(scenes)
}

/// The recording a scene names: a file of its own inside the fixtures folder.
///
/// A link is refused wherever it points. So is a name that leads out of the folder once
/// every link on the way to it is followed. The reason names the recording and no path.
fn recording(fixtures: &Path, name: &str) -> Result<PathBuf, String> {
    let path = fixtures.join(name);
    let missing = || format!("{name} is not a recording in the fixtures folder");
    let kind = std::fs::symlink_metadata(&path)
        .map_err(|_| missing())?
        .file_type();
    if kind.is_symlink() {
        return Err(format!(
            "{name} is a link, and a recording must be a file of its own"
        ));
    }
    if !kind.is_file() {
        return Err(missing());
    }
    let outside = || format!("{name} is outside the fixtures folder");
    let real = path.canonicalize().map_err(|_| outside())?;
    let folder = fixtures.canonicalize().map_err(|_| outside())?;
    if real.parent() != Some(folder.as_path()) {
        return Err(outside());
    }
    Ok(real)
}

fn parse_scene(name: &str, text: &str) -> Result<Scene, String> {
    if name.is_empty()
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return Err("a scene is named in lower-case letters, digits and hyphens".into());
    }
    let file: SceneFile = toml::from_str(text).map_err(|error| error.to_string())?;
    // A recording is named, never located: nothing outside the fixtures folder is read.
    let plain = Path::new(&file.fixture)
        .file_name()
        .is_some_and(|base| base == file.fixture.as_str());
    if !plain || !file.fixture.ends_with(".jsonl") {
        return Err(format!(
            "fixture {:?} must be the name of a .jsonl file, without a folder",
            file.fixture
        ));
    }
    if !(20..=300).contains(&file.cols) || !(5..=100).contains(&file.rows) {
        return Err("cols must be 20 to 300 and rows 5 to 100".into());
    }
    if file.steps.is_empty() {
        return Err("a scene needs at least one step".into());
    }
    for (index, step) in file.steps.iter().enumerate() {
        let number = index + 1;
        if step.expect.is_empty() || step.expect.iter().any(String::is_empty) {
            return Err(format!("step {number} must expect some text"));
        }
        if step.late.iter().any(String::is_empty) {
            return Err(format!("step {number} names empty text as late"));
        }
        for key in &step.press {
            if key_bytes(key).is_none() {
                return Err(format!("step {number} presses an unknown key {key:?}"));
            }
        }
    }
    Ok(Scene {
        name: name.to_string(),
        fixture: file.fixture,
        recording: PathBuf::new(),
        cols: file.cols,
        rows: file.rows,
        steps: file.steps,
    })
}

/// The bytes a terminal sends for a named key. One printable character names itself.
fn key_bytes(key: &str) -> Option<Vec<u8>> {
    let bytes: &[u8] = match key {
        "enter" => b"\r",
        "esc" => b"\x1b",
        "tab" => b"\t",
        "space" => b" ",
        "backspace" => b"\x7f",
        "up" => b"\x1b[A",
        "down" => b"\x1b[B",
        "right" => b"\x1b[C",
        "left" => b"\x1b[D",
        "ctrl+c" => b"\x03",
        other => {
            let mut chars = other.chars();
            return match (chars.next(), chars.next()) {
                (Some(only), None) if !only.is_control() => Some(other.as_bytes().to_vec()),
                _ => None,
            };
        }
    };
    Some(bytes.to_vec())
}

/// What a scene produced.
struct Rendered {
    svg: String,
    cast: String,
}

/// Why a scene did not render.
enum Failure {
    /// The screen showed text that a step names as late. Running the scene again may not.
    Late(String),
    Other(String),
}

impl From<String> for Failure {
    fn from(problem: String) -> Self {
        Self::Other(problem)
    }
}

impl From<&str> for Failure {
    fn from(problem: &str) -> Self {
        Self::Other(problem.to_string())
    }
}

/// Run one scene and draw its screens, again from the start when a capture came too late.
fn render_steadily(
    scene: &Scene,
    talaria: &Path,
    gateway: &Path,
    step_limit: Duration,
) -> Result<Rendered, String> {
    let mut late = String::new();
    for _ in 0..TRIES {
        match render(scene, talaria, gateway, step_limit) {
            Ok(rendered) => return Ok(rendered),
            Err(Failure::Other(problem)) => return Err(problem),
            Err(Failure::Late(problem)) => late = problem,
        }
    }
    Err(format!("{late}, in each of {TRIES} tries"))
}

/// Run one scene once and draw its screens.
///
/// No error from here repeats anything that was on the screen, or the temporary home the
/// scene ran in: an error is read in places the pictures are not, such as a build log.
fn render(
    scene: &Scene,
    talaria: &Path,
    gateway: &Path,
    step_limit: Duration,
) -> Result<Rendered, Failure> {
    let home = tempfile::Builder::new()
        .prefix("talaria-demo-")
        .tempdir()
        .map_err(|_| "no temporary home could be made")?;
    let gateway = Gateway::start(gateway, &scene.recording)?;
    seed(home.path(), &gateway.url).map_err(|_| "the temporary home could not be written")?;
    let mut terminal = Terminal::spawn(talaria, home.path(), scene.cols, scene.rows)?;
    let mut screens = Vec::new();
    for (index, step) in scene.steps.iter().enumerate() {
        let number = index + 1;
        let screen = match terminal.settle(step, step_limit) {
            Ok(screen) => screen,
            Err(Failure::Late(problem)) => {
                return Err(Failure::Late(format!("step {number}: {problem}")));
            }
            Err(Failure::Other(problem)) => return Err(format!("step {number}: {problem}").into()),
        };
        screens.push(screen);
        let mut keys = step.typed.clone().unwrap_or_default().into_bytes();
        for key in &step.press {
            keys.extend(key_bytes(key).unwrap_or_default());
        }
        terminal.send(&keys)?;
    }
    let last = screens.last().ok_or("the scene has no step")?;
    let rendered = Rendered {
        svg: svg(&scene.name, last),
        cast: cast(scene.cols, scene.rows, &screens),
    };
    // Every screen is searched, then both files, before the caller is given anything to
    // write.
    let private = private_text(home.path());
    let pids = [std::process::id(), gateway.child.id(), terminal.pid];
    for (index, screen) in screens.iter().enumerate() {
        let text = screen.contents();
        let mut found = screen_leaks(&text, &private);
        found.extend(pid_leaks(&text, &pids));
        refuse(found).map_err(|problem| format!("step {}: {problem}", index + 1))?;
    }
    let mut found = leaks(&rendered.svg, &private);
    found.extend(leaks(&rendered.cast, &private));
    refuse(found)?;
    Ok(rendered)
}

/// An error naming the kinds of text that may not be drawn, when any were found.
fn refuse(mut found: Vec<String>) -> Result<(), String> {
    found.sort();
    found.dedup();
    if found.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "the screen shows private or changing text: {}",
            found.join(", ")
        ))
    }
}

/// The gateway double, playing one recording. It is killed when dropped.
struct Gateway {
    child: std::process::Child,
    url: String,
}

impl Gateway {
    fn start(binary: &Path, fixture: &Path) -> Result<Self, String> {
        let mut child = Command::new(binary)
            .arg("--auto-approve")
            .arg("--replay")
            .arg(fixture)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "the gateway double did not start")?;
        let stdout = child.stdout.take();
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let mut line = String::new();
            if let Some(stdout) = stdout {
                let mut reader = BufReader::new(stdout);
                let _ = reader.read_line(&mut line);
                let _ = sender.send(line);
                // Keep reading so the double never blocks on a full pipe.
                let _ = std::io::copy(&mut reader, &mut std::io::sink());
            }
        });
        let url = receiver.recv_timeout(GATEWAY_LIMIT).unwrap_or_default();
        let url = url.trim().to_string();
        let mut gateway = Self { child, url };
        // Only a double on this machine is ever attached to.
        if !gateway.url.starts_with("http://127.0.0.1:") {
            let _ = gateway.child.kill();
            return Err("the gateway double did not print a loopback address".into());
        }
        Ok(gateway)
    }
}

impl Drop for Gateway {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Write Talaria's configuration folder under `home`: the settings, the remote, and a
/// sign-in the double takes.
fn seed(home: &Path, url: &str) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let home = &home.join(".talaria");
    let write = |path: &Path, text: &str, mode: u32| {
        std::fs::write(path, text)
            .and_then(|()| std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)))
            .map_err(|error| format!("{}: {error}", path.display()))
    };
    let credentials = home.join("remote-credentials");
    let sign_in = credentials.join(SIGN_IN);
    let tokens = sign_in.join("remote-tokens");
    std::fs::create_dir_all(&tokens).map_err(|error| format!("{}: {error}", tokens.display()))?;
    for folder in [&credentials, &sign_in, &tokens] {
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))
            .map_err(|error| format!("{}: {error}", folder.display()))?;
    }
    write(&home.join("config.toml"), CONFIG, 0o600)?;
    write(
        &home.join("remotes.toml"),
        &format!("[remotes.{REMOTE}]\nurl = {url:?}\nsign_in = {SIGN_IN:?}\n"),
        0o600,
    )?;
    write(&sign_in.join("gateway"), url.trim_end_matches('/'), 0o600)?;
    // The double accepts these two placeholder tokens and nothing else does.
    let expires = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |now| now.as_secs())
        + 11 * 3600;
    let token = serde_json::json!({
        "version": 1,
        "access_token": "SENTINEL-access",
        "refresh_token": "SENTINEL-refresh",
        "expires_at": expires,
        "provider": "basic",
        "user_id": "fixture",
        "saved_at": 1,
    });
    write(
        &tokens.join(format!("{REMOTE}.json")),
        &token.to_string(),
        0o600,
    )
}

/// `talaria` in a pseudo-terminal, with a screen that follows its output.
struct Terminal {
    child: Box<dyn portable_pty::Child + Send + Sync>,
    pid: u32,
    writer: Box<dyn Write + Send>,
    output: mpsc::Receiver<Vec<u8>>,
    parser: vt100::Parser,
    /// The end of the output seen so far, for a query split across two reads.
    tail: Vec<u8>,
    _master: Box<dyn portable_pty::MasterPty + Send>,
}

impl Terminal {
    fn spawn(binary: &Path, home: &Path, cols: u16, rows: u16) -> Result<Self, String> {
        let unavailable = |what: &str| format!("the pseudo-terminal failed to {what}");
        let pair = portable_pty::native_pty_system()
            .openpty(portable_pty::PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|_| unavailable("open"))?;
        let mut command = portable_pty::CommandBuilder::new(binary);
        command.args(["--remote", REMOTE]);
        command.cwd(home);
        // Nothing of the caller's environment reaches the screen, and no Hermes home is named.
        command.env_clear();
        for (key, value) in [
            ("PATH", "/usr/bin:/bin"),
            ("TERM", "xterm-256color"),
            ("COLORTERM", "truecolor"),
            ("LANG", "C.UTF-8"),
        ] {
            command.env(key, value);
        }
        for key in ["HOME", "TMPDIR"] {
            command.env(key, home);
        }
        let writer = pair
            .master
            .take_writer()
            .map_err(|_| unavailable("write"))?;
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|_| unavailable("read"))?;
        let child = pair
            .slave
            .spawn_command(command)
            .map_err(|_| "the program did not start")?;
        drop(pair.slave);
        let (sender, output) = mpsc::channel();
        std::thread::spawn(move || {
            let mut bytes = [0; 16384];
            while let Ok(count) = reader.read(&mut bytes) {
                if count == 0 || sender.send(bytes[..count].to_vec()).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            pid: child.process_id().unwrap_or_default(),
            child,
            writer,
            output,
            parser: vt100::Parser::new(rows, cols, 0),
            tail: Vec::new(),
            _master: pair.master,
        })
    }

    fn send(&mut self, keys: &[u8]) -> Result<(), String> {
        self.writer
            .write_all(keys)
            .and_then(|()| self.writer.flush())
            .map_err(|error| format!("the keys could not be sent: {error}"))
    }

    /// Follow the output until the screen holds the step's text and has stopped changing.
    fn settle(&mut self, step: &Step, limit: Duration) -> Result<vt100::Screen, Failure> {
        let started = Instant::now();
        let mut shown = self.parser.screen().contents_formatted();
        let mut changed = Instant::now();
        loop {
            let ended = match self.output.recv_timeout(POLL) {
                Ok(chunk) => {
                    self.feed(&chunk)?;
                    false
                }
                Err(mpsc::RecvTimeoutError::Timeout) => false,
                Err(mpsc::RecvTimeoutError::Disconnected) => true,
            };
            let now = self.parser.screen().contents_formatted();
            if now != shown {
                shown = now;
                changed = Instant::now();
            }
            let text = self.parser.screen().contents();
            // An error names a text by its place in the scene file. It never repeats the
            // screen, which has not been searched for private text at this point.
            if let Some(late) = step
                .late
                .iter()
                .position(|late| text.contains(late.as_str()))
            {
                return Err(Failure::Late(format!(
                    "the screen was captured too late: late text {} of {} was showing",
                    late + 1,
                    step.late.len()
                )));
            }
            let missing = step
                .expect
                .iter()
                .position(|wanted| !text.contains(wanted.as_str()))
                .map(|missing| format!("expected text {} of {}", missing + 1, step.expect.len()));
            if missing.is_none() && changed.elapsed() >= QUIET {
                return Ok(self.parser.screen().clone());
            }
            let exited = ended || matches!(self.child.try_wait(), Ok(Some(_)));
            if exited || started.elapsed() >= limit {
                let why = match (missing, exited) {
                    (Some(wanted), true) => {
                        format!("the screen never showed {wanted}; the program exited")
                    }
                    (Some(wanted), false) => format!("the screen never showed {wanted}"),
                    (None, true) => "the program exited before the screen settled".to_string(),
                    (None, false) => "the screen never stopped changing".to_string(),
                };
                return Err(why.into());
            }
        }
    }

    /// Put output on the screen and answer the queries a terminal answers.
    fn feed(&mut self, chunk: &[u8]) -> Result<(), String> {
        let old = self.tail.len();
        self.tail.extend_from_slice(chunk);
        let mut fed = old;
        let mut replies = Vec::new();
        for (end, query) in queries(&self.tail, old) {
            self.parser.process(&self.tail[fed..end]);
            fed = end;
            match query {
                Query::CursorPosition => {
                    let (row, col) = self.parser.screen().cursor_position();
                    let _ = write!(replies, "\x1b[{};{}R", row + 1, col + 1);
                }
                Query::SynchronizedOutput => replies.extend_from_slice(b"\x1b[?2026;2$y"),
                Query::DeviceAttributes => replies.extend_from_slice(b"\x1b[?62;c"),
            }
        }
        self.parser.process(&self.tail[fed..]);
        let keep = self.tail.len().saturating_sub(LONGEST_QUERY - 1);
        self.tail.drain(..keep);
        if replies.is_empty() {
            Ok(())
        } else {
            self.send(&replies)
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Query {
    CursorPosition,
    SynchronizedOutput,
    DeviceAttributes,
}

const QUERIES: [(&[u8], Query); 3] = [
    (b"\x1b[6n", Query::CursorPosition),
    (b"\x1b[?2026$p", Query::SynchronizedOutput),
    (b"\x1b[c", Query::DeviceAttributes),
];
const LONGEST_QUERY: usize = 9;

/// The queries in `bytes` that end after `seen`, with the offset just past each, in order.
/// The bytes before `seen` were looked at already; they are there for a query cut in two.
fn queries(bytes: &[u8], seen: usize) -> Vec<(usize, Query)> {
    let mut found = Vec::new();
    for start in 0..bytes.len() {
        for (text, query) in QUERIES {
            let end = start + text.len();
            if end > seen && bytes[start..].starts_with(text) {
                found.push((end, query));
            }
        }
    }
    found
}

/// A cell's colours and weight, with the terminal's defaults filled in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Style {
    foreground: Rgb,
    background: Rgb,
    bold: bool,
    italic: bool,
    underline: bool,
}

impl Style {
    fn of(cell: &vt100::Cell) -> Self {
        let mut foreground = rgb(cell.fgcolor(), FOREGROUND);
        let mut background = rgb(cell.bgcolor(), BACKGROUND);
        if cell.inverse() {
            std::mem::swap(&mut foreground, &mut background);
        }
        if cell.dim() {
            let half = |ink: u8, paper: u8| ((u16::from(ink) + u16::from(paper)) / 2) as u8;
            foreground = (
                half(foreground.0, background.0),
                half(foreground.1, background.1),
                half(foreground.2, background.2),
            );
        }
        Self {
            foreground,
            background,
            bold: cell.bold(),
            italic: cell.italic(),
            underline: cell.underline(),
        }
    }
}

/// A terminal colour as red, green and blue, by the xterm palette.
fn rgb(color: vt100::Color, default: Rgb) -> Rgb {
    const BASE: [Rgb; 16] = [
        (0x00, 0x00, 0x00),
        (0xcd, 0x00, 0x00),
        (0x00, 0xcd, 0x00),
        (0xcd, 0xcd, 0x00),
        (0x00, 0x00, 0xee),
        (0xcd, 0x00, 0xcd),
        (0x00, 0xcd, 0xcd),
        (0xe5, 0xe5, 0xe5),
        (0x7f, 0x7f, 0x7f),
        (0xff, 0x00, 0x00),
        (0x00, 0xff, 0x00),
        (0xff, 0xff, 0x00),
        (0x5c, 0x5c, 0xff),
        (0xff, 0x00, 0xff),
        (0x00, 0xff, 0xff),
        (0xff, 0xff, 0xff),
    ];
    match color {
        vt100::Color::Default => default,
        vt100::Color::Rgb(red, green, blue) => (red, green, blue),
        vt100::Color::Idx(index) if index < 16 => BASE[usize::from(index)],
        vt100::Color::Idx(index) if index < 232 => {
            let level = |step: u8| if step == 0 { 0 } else { 55 + step * 40 };
            let cube = index - 16;
            (level(cube / 36), level(cube / 6 % 6), level(cube % 6))
        }
        vt100::Color::Idx(index) => {
            let grey = 8 + (index - 232) * 10;
            (grey, grey, grey)
        }
    }
}

/// A run of cells in one row that share a style.
struct Run {
    col: u16,
    /// What each cell holds and how many columns it takes. Widths are counted in cells,
    /// never in bytes: a nonbreaking space is two bytes and one cell.
    cells: Vec<(String, u16)>,
    style: Style,
}

impl Run {
    /// How many columns the run takes.
    fn width(&self) -> u16 {
        self.cells.iter().map(|(_, width)| width).sum()
    }

    /// Whether every cell is empty or holds only white space of some kind.
    fn is_blank(&self) -> bool {
        self.cells.iter().all(|(text, _)| blank(text))
    }
}

fn blank(text: &str) -> bool {
    text.chars().all(char::is_whitespace)
}

/// The rows of the screen as runs of equally styled cells. Rows below the last one with
/// anything on it are left out.
fn runs(screen: &vt100::Screen) -> Vec<Vec<Run>> {
    let (rows, cols) = screen.size();
    let mut all: Vec<Vec<Run>> = Vec::new();
    for row in 0..rows {
        let mut line: Vec<Run> = Vec::new();
        for col in 0..cols {
            let Some(cell) = screen.cell(row, col) else {
                continue;
            };
            if cell.is_wide_continuation() {
                continue;
            }
            let style = Style::of(cell);
            let text = if cell.has_contents() {
                cell.contents().to_string()
            } else {
                " ".to_string()
            };
            let width = if cell.is_wide() { 2 } else { 1 };
            match line.last_mut() {
                Some(run) if run.style == style && run.col + run.width() == col => {
                    run.cells.push((text, width));
                }
                _ => line.push(Run {
                    col,
                    cells: vec![(text, width)],
                    style,
                }),
            }
        }
        all.push(line);
    }
    let blank = |line: &Vec<Run>| {
        line.iter()
            .all(|run| run.is_blank() && run.style.background == BACKGROUND)
    };
    while all.last().is_some_and(blank) {
        all.pop();
    }
    all
}

fn hex((red, green, blue): Rgb) -> String {
    format!("#{red:02x}{green:02x}{blue:02x}")
}

fn escape(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            ch if ch.is_control() => {}
            ch => out.push(ch),
        }
    }
}

/// Draw the screen as an SVG that reads the same on a light page and a dark one: it paints
/// its own background, names its own colours and carries its own size.
///
/// Every run of text is placed at its column and stretched to the width of its cells, so
/// columns line up whichever of the listed fonts the viewer has.
fn svg(name: &str, screen: &vt100::Screen) -> String {
    let lines = runs(screen);
    let (_, cols) = screen.size();
    let width = u32::from(cols) * CELL_W + 2 * PAD_X;
    let height = lines.len() as u32 * CELL_H + 2 * PAD_Y;
    let mut out = String::new();
    let _ = writeln!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" width="{width}" height="{height}" role="img" font-family="{FONT_STACK}" font-size="{FONT_SIZE}" xml:space="preserve">"#
    );
    out.push_str("<title>Talaria: ");
    escape(&mut out, name);
    out.push_str("</title>\n");
    let _ = writeln!(
        out,
        r#"<rect width="{width}" height="{height}" rx="6" fill="{}"/>"#,
        hex(BACKGROUND)
    );
    for (row, line) in lines.iter().enumerate() {
        let top = PAD_Y + row as u32 * CELL_H;
        for run in line {
            if run.style.background != BACKGROUND {
                let _ = writeln!(
                    out,
                    r#"<rect x="{}" y="{top}" width="{}" height="{CELL_H}" fill="{}"/>"#,
                    PAD_X + u32::from(run.col) * CELL_W,
                    u32::from(run.width()) * CELL_W,
                    hex(run.style.background)
                );
            }
        }
        for run in line {
            // Blank cells at either end need no text; the ones inside keep their place.
            let lead = run.cells.iter().take_while(|(text, _)| blank(text)).count();
            let tail = run.cells[lead..]
                .iter()
                .rev()
                .take_while(|(text, _)| blank(text))
                .count();
            let shown = &run.cells[lead..run.cells.len() - tail];
            if shown.is_empty() {
                continue;
            }
            let columns = |cells: &[(String, u16)]| -> u32 {
                cells.iter().map(|(_, width)| u32::from(*width)).sum()
            };
            let text: String = shown.iter().map(|(text, _)| text.as_str()).collect();
            let text = text.as_str();
            let _ = write!(
                out,
                r#"<text x="{}" y="{}" textLength="{}" lengthAdjust="spacingAndGlyphs" fill="{}""#,
                PAD_X + (u32::from(run.col) + columns(&run.cells[..lead])) * CELL_W,
                top + BASELINE,
                columns(shown) * CELL_W,
                hex(run.style.foreground)
            );
            if run.style.bold {
                out.push_str(r#" font-weight="bold""#);
            }
            if run.style.italic {
                out.push_str(r#" font-style="italic""#);
            }
            if run.style.underline {
                out.push_str(r#" text-decoration="underline""#);
            }
            out.push('>');
            escape(&mut out, text);
            out.push_str("</text>\n");
        }
    }
    out.push_str("</svg>\n");
    out
}

/// The screens as an asciicast, version 2: one whole screen every [`CAST_STEP`] seconds.
/// The times are made up, so the same screens always give the same file.
fn cast(cols: u16, rows: u16, screens: &[vt100::Screen]) -> String {
    let mut out = format!("{{\"version\": 2, \"width\": {cols}, \"height\": {rows}}}\n");
    let mut line = |time: f64, data: &str| {
        let event = serde_json::json!([time, "o", data]);
        out.push_str(&event.to_string());
        out.push('\n');
    };
    for (index, screen) in screens.iter().enumerate() {
        line(index as f64 * CAST_STEP, &repaint(screen));
    }
    line(
        screens.len().saturating_sub(1) as f64 * CAST_STEP + CAST_HOLD,
        "",
    );
    out
}

/// The escape sequences that paint this screen on a cleared terminal.
///
/// They are written from the cells as they look, not as they were reached: a cell that was
/// never written and one that holds a space look the same and are painted the same.
fn repaint(screen: &vt100::Screen) -> String {
    let mut out = String::from("\x1b[?25l\x1b[0m\x1b[H\x1b[2J");
    for (row, line) in runs(screen).iter().enumerate() {
        for run in line {
            if run.is_blank() && run.style.background == BACKGROUND {
                continue;
            }
            let _ = write!(out, "\x1b[{};{}H\x1b[0", row + 1, run.col + 1);
            for (set, code) in [
                (run.style.bold, 1),
                (run.style.italic, 3),
                (run.style.underline, 4),
            ] {
                if set {
                    let _ = write!(out, ";{code}");
                }
            }
            if run.style.foreground != FOREGROUND {
                let (red, green, blue) = run.style.foreground;
                let _ = write!(out, ";38;2;{red};{green};{blue}");
            }
            if run.style.background != BACKGROUND {
                let (red, green, blue) = run.style.background;
                let _ = write!(out, ";48;2;{red};{green};{blue}");
            }
            out.push('m');
            for (text, _) in &run.cells {
                out.push_str(text);
            }
        }
    }
    out.push_str("\x1b[0m");
    out
}

/// Text that must never reach a rendered file, each with the name it is reported by.
fn private_text(home: &Path) -> BTreeMap<String, String> {
    let mut private = BTreeMap::new();
    for (name, text) in [
        ("a home folder path", "/Users/"),
        ("a home folder path", "/home/"),
        ("a home folder path", "/root/"),
        ("a temporary path", "/tmp/"),
        ("a temporary path", "/private/"),
        ("a temporary path", "/var/folders/"),
        ("a loopback address", "127.0.0.1"),
        ("a loopback address", "localhost"),
        ("a loopback address", "[::1]"),
        ("a sign-in token", "SENTINEL-"),
    ] {
        private.insert(text.to_string(), name.to_string());
    }
    let mut paths = vec![home.to_path_buf()];
    paths.extend(home.canonicalize());
    paths.extend(std::env::var_os("HOME").map(PathBuf::from));
    for path in paths {
        let text = path.to_string_lossy().into_owned();
        if text.len() > 1 {
            private.insert(text, "a local path".to_string());
        }
    }
    for key in ["USER", "LOGNAME"] {
        if let Ok(user) = std::env::var(key) {
            private.insert(user, "the user name".to_string());
        }
    }
    let host = Command::new("hostname")
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .unwrap_or_default();
    let short = host.split('.').next().unwrap_or_default().to_string();
    for name in [host, short] {
        private.insert(name, "the host name".to_string());
    }
    // A name of one or two letters would match by accident and tells nobody anything.
    private.retain(|text, _| text.len() >= 3);
    private
}

/// Text that may not be published whatever else is around it, each with the kind it is
/// reported as. Letter case is ignored.
const NEVER_SHOWN: [(&str, &str); 12] = [
    ("authorization", "a sign-in header"),
    ("bearer ", "a sign-in header"),
    ("cookie:", "a sign-in header"),
    ("file://", "a link to a local file"),
    ("token", "a word for a secret"),
    ("ticket", "a word for a secret"),
    ("password", "a word for a secret"),
    ("passwd", "a word for a secret"),
    ("secret", "a word for a secret"),
    ("api_key", "a word for a secret"),
    ("api-key", "a word for a secret"),
    ("apikey", "a word for a secret"),
];

/// The kinds of private or changing text found in `text`, each named once.
fn leaks(text: &str, private: &BTreeMap<String, String>) -> Vec<String> {
    let mut found = Vec::new();
    for (needle, name) in private {
        let hit = if name == "the user name" || name == "the host name" {
            has_word(text, needle)
        } else {
            text.contains(needle.as_str())
        };
        if hit {
            found.push(name.clone());
        }
    }
    let lower = text.to_lowercase();
    for (needle, name) in NEVER_SHOWN {
        if lower.contains(needle) {
            found.push(name.to_string());
        }
    }
    if has_shape(text, "dddd-dd-dd") {
        found.push("a date".to_string());
    }
    if has_shape(text, "dd:dd:dd") {
        found.push("a time of day".to_string());
    }
    found.sort();
    found.dedup();
    found
}

/// The kinds of private or changing text on a screen.
///
/// The rows are searched as they stand and again joined end to end, because a word too
/// long for a row is cut wherever the row ends and goes on after the next row's indent.
fn screen_leaks(text: &str, private: &BTreeMap<String, String>) -> Vec<String> {
    let joined: String = text.lines().map(str::trim).collect();
    let mut found = leaks(text, private);
    found.extend(leaks(&joined, private));
    found.sort();
    found.dedup();
    found
}

/// Whether one of the process ids stands on the screen as a number of its own.
///
/// An id below 1000 is not looked for: a number that short is on the screen for other
/// reasons, such as a count of lines. A run that showed one would still differ from the
/// kept files, which `--check` reports.
fn pid_leaks(text: &str, pids: &[u32]) -> Vec<String> {
    let shown = pids
        .iter()
        .filter(|pid| **pid >= 1000)
        .any(|pid| has_word(text, &pid.to_string()));
    if shown {
        vec!["a process id".to_string()]
    } else {
        Vec::new()
    }
}

/// Whether `word` is in `text` with no letter or digit against either end of it.
fn has_word(text: &str, word: &str) -> bool {
    let joined = |neighbour: Option<char>| neighbour.is_some_and(char::is_alphanumeric);
    text.match_indices(word).any(|(start, _)| {
        !joined(text[..start].chars().next_back())
            && !joined(text[start + word.len()..].chars().next())
    })
}

/// Whether `text` holds the shape somewhere: `d` is any digit, anything else is itself.
fn has_shape(text: &str, shape: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let shape: Vec<char> = shape.chars().collect();
    chars.windows(shape.len()).any(|window| {
        window.iter().zip(&shape).all(|(ch, want)| match want {
            'd' => ch.is_ascii_digit(),
            want => ch == want,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(rows: u16, cols: u16, output: &[u8]) -> vt100::Screen {
        let mut parser = vt100::Parser::new(rows, cols, 0);
        parser.process(output);
        parser.screen().clone()
    }

    const SCENE: &str = r#"
fixture = "tool-diff.jsonl"
cols = 100
rows = 24

[[step]]
expect = ["Type a message"]
type = "hello"

[[step]]
expect = ["hello"]
late = ["s left"]
press = ["enter", "1"]
"#;

    #[test]
    fn a_scene_file_names_its_recording_its_size_and_its_steps() {
        let scene = parse_scene("answer-and-diff", SCENE).expect("scene");
        assert_eq!(scene.fixture, "tool-diff.jsonl");
        assert_eq!((scene.cols, scene.rows), (100, 24));
        assert_eq!(scene.steps.len(), 2);
        assert_eq!(scene.steps[0].typed.as_deref(), Some("hello"));
        assert_eq!(scene.steps[1].late, ["s left"]);
        assert_eq!(scene.steps[1].press, ["enter", "1"]);
    }

    #[test]
    fn a_scene_file_is_refused_with_the_reason() {
        let refused = |name: &str, text: &str| parse_scene(name, text).expect_err("refused");
        assert!(refused("Bad Name", SCENE).contains("lower-case"));
        // A recording is a name inside the fixtures folder, never a path out of it.
        for fixture in [
            "../secrets.jsonl",
            "/etc/passwd",
            "sub/a.jsonl",
            "notes.txt",
            "",
        ] {
            let text = SCENE.replace("tool-diff.jsonl", fixture);
            assert!(refused("scene", &text).contains("fixture"), "{fixture}");
        }
        assert!(refused("scene", &SCENE.replace("cols = 100", "cols = 5")).contains("cols"));
        assert!(refused("scene", &SCENE.replace("\"enter\"", "\"hyper\"")).contains("hyper"));
        assert!(
            refused(
                "scene",
                &SCENE.replace("expect = [\"hello\"]", "expect = []")
            )
            .contains("step 2")
        );
        assert!(refused("scene", "fixture = \"a.jsonl\"\ncols = 80\nrows = 24\n").contains("step"));
        assert!(refused("scene", &format!("{SCENE}\nsleep = 3\n")).contains("sleep"));
    }

    #[test]
    fn a_nested_build_drops_what_cargo_said_about_this_package() {
        for key in [
            "CARGO_MANIFEST_DIR",
            "CARGO_MANIFEST_PATH",
            "CARGO_PKG_NAME",
            "CARGO_PKG_VERSION",
            "CARGO_CRATE_NAME",
            "CARGO_BIN_NAME",
            "CARGO_BIN_EXE_talaria-demo",
            "CARGO_PRIMARY_PACKAGE",
            "OUT_DIR",
        ] {
            assert!(describes_this_package(key), "{key}");
        }
        // What chooses the cargo, its home, its target folder and its settings stays.
        for key in [
            "CARGO",
            "CARGO_HOME",
            "CARGO_TARGET_DIR",
            "CARGO_INCREMENTAL",
            "CARGO_BUILD_JOBS",
            "CARGO_ENCODED_RUSTFLAGS",
            "RUSTUP_HOME",
            "PATH",
        ] {
            assert!(!describes_this_package(key), "{key}");
        }
    }

    #[test]
    fn keys_are_named_or_are_one_character() {
        assert_eq!(key_bytes("enter").as_deref(), Some(&b"\r"[..]));
        assert_eq!(key_bytes("up").as_deref(), Some(&b"\x1b[A"[..]));
        assert_eq!(key_bytes("ctrl+c").as_deref(), Some(&b"\x03"[..]));
        assert_eq!(key_bytes("1").as_deref(), Some(&b"1"[..]));
        assert_eq!(key_bytes("é").as_deref(), Some("é".as_bytes()));
        assert_eq!(key_bytes("return"), None);
        assert_eq!(key_bytes(""), None);
    }

    #[test]
    fn queries_are_found_once_even_when_cut_in_two() {
        let all = b"text\x1b[6nmore\x1b[?2026$p\x1b[c";
        assert_eq!(
            queries(all, 0),
            [
                (8, Query::CursorPosition),
                (21, Query::SynchronizedOutput),
                (24, Query::DeviceAttributes),
            ]
        );
        // The first six bytes were seen in an earlier read: the query that ended there is
        // not answered again, and the one that straddles the two reads is found.
        let cut = b"\x1b[6n\x1b[?2026$p";
        assert_eq!(queries(cut, 6), [(13, Query::SynchronizedOutput)]);
        assert_eq!(queries(b"plain \x1b[1mbold\x1b[0m", 0), []);
    }

    #[test]
    fn colours_follow_the_xterm_palette() {
        assert_eq!(rgb(vt100::Color::Default, FOREGROUND), FOREGROUND);
        assert_eq!(rgb(vt100::Color::Rgb(1, 2, 3), FOREGROUND), (1, 2, 3));
        assert_eq!(rgb(vt100::Color::Idx(1), FOREGROUND), (0xcd, 0, 0));
        assert_eq!(rgb(vt100::Color::Idx(16), FOREGROUND), (0, 0, 0));
        assert_eq!(rgb(vt100::Color::Idx(196), FOREGROUND), (255, 0, 0));
        assert_eq!(rgb(vt100::Color::Idx(231), FOREGROUND), (255, 255, 255));
        assert_eq!(rgb(vt100::Color::Idx(232), FOREGROUND), (8, 8, 8));
        assert_eq!(rgb(vt100::Color::Idx(255), FOREGROUND), (238, 238, 238));
    }

    #[test]
    fn the_svg_paints_its_own_background_and_places_each_run_on_the_grid() {
        let shown = screen(
            6,
            20,
            b"ab  \x1b[1;38;2;255;0;0mred\x1b[0m <&>\r\n\x1b[44m  on blue  \x1b[0m\r\n\x1b[7minv\x1b[0m",
        );
        let image = svg("unit", &shown);
        // It carries its own size, background and fonts, so the page behind it does not matter.
        assert!(image.contains(r#"viewBox="0 0 198 72""#), "{image}");
        assert!(image.contains(r##"<rect width="198" height="72" rx="6" fill="#0d1117"/>"##));
        assert!(image.contains("ui-monospace") && image.contains("monospace\""));
        assert!(image.contains("<title>Talaria: unit</title>"));
        // Three rows have something on them; the blank rows below are left out.
        assert_eq!(image.matches("<text ").count(), 5, "{image}");
        // Plain text takes the default colour, at its column, as wide as its cells.
        assert!(image.contains(
            r##"<text x="9" y="22" textLength="18" lengthAdjust="spacingAndGlyphs" fill="#e6edf3">ab</text>"##
        ));
        assert!(image.contains(
            r##"<text x="45" y="22" textLength="27" lengthAdjust="spacingAndGlyphs" fill="#ff0000" font-weight="bold">red</text>"##
        ));
        // Markup characters are escaped, and blank cells at the ends of a run are not drawn.
        assert!(image.contains(r##"textLength="27" lengthAdjust="spacingAndGlyphs" fill="#e6edf3">&lt;&amp;&gt;</text>"##));
        assert!(image.contains(r##"<rect x="9" y="27" width="99" height="18" fill="#0000ee"/>"##));
        assert!(image.contains(
            r##"<text x="27" y="40" textLength="63" lengthAdjust="spacingAndGlyphs" fill="#e6edf3">on blue</text>"##
        ));
        // Reverse video swaps the two colours.
        assert!(image.contains(r##"<rect x="9" y="45" width="27" height="18" fill="#e6edf3"/>"##));
        assert!(image.contains(r##"fill="#0d1117">inv</text>"##));
        // The same screen always gives the same file.
        assert_eq!(image, svg("unit", &shown));
    }

    #[test]
    fn whitespace_that_is_not_a_plain_space_still_takes_its_cell() {
        // A nonbreaking space is two bytes and an em space three, and each is one cell.
        for space in ['\u{a0}', '\u{2003}'] {
            let shown = screen(2, 12, format!("{space}X").as_bytes());
            let image = svg("space", &shown);
            assert!(
                image.contains(
                    r##"<text x="18" y="22" textLength="9" lengthAdjust="spacingAndGlyphs" fill="#e6edf3">X</text>"##
                ),
                "{space:?}: {image}"
            );
            // Inside a run it keeps its place, and the run is as wide as its cells.
            let shown = screen(2, 12, format!("a{space}b{space}").as_bytes());
            let image = svg("space", &shown);
            assert!(
                image.contains(&format!(
                    r##"<text x="9" y="22" textLength="27" lengthAdjust="spacingAndGlyphs" fill="#e6edf3">a{space}b</text>"##
                )),
                "{space:?}: {image}"
            );
            // A row of nothing else is blank.
            let shown = screen(2, 12, format!("{space}{space}").as_bytes());
            assert!(!svg("space", &shown).contains("<text "));
            assert!(!repaint(&shown).contains(space));
        }
    }

    #[test]
    fn sign_in_text_and_links_to_files_are_named_by_kind() {
        let private = private_text(Path::new("/var/folders/zz/demo-home"));
        let found = |text: &str| leaks(text, &private);
        assert_eq!(found("Authorization: Bearer abc123"), ["a sign-in header"]);
        assert_eq!(found("authorization: basic Zm9v"), ["a sign-in header"]);
        assert_eq!(found("BEARER abc123"), ["a sign-in header"]);
        assert_eq!(found("Cookie: session=abc"), ["a sign-in header"]);
        assert_eq!(found("see /root/.ssh/config"), ["a home folder path"]);
        assert_eq!(
            found("open file:///srv/notes.txt"),
            ["a link to a local file"]
        );
        assert_eq!(found("FILE://srv/notes.txt"), ["a link to a local file"]);
        for word in [
            "token", "Ticket", "PASSWORD", "passwd", "secret", "api_key", "api-key",
        ] {
            assert_eq!(
                found(&format!("your {word} here")),
                ["a word for a secret"],
                "{word}"
            );
        }
        assert_eq!(found("http://[::1]:8642"), ["a loopback address"]);
        assert_eq!(
            found("an ordinary answer about files and keys"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn text_cut_by_the_edge_of_the_screen_is_still_found() {
        let private = private_text(Path::new("/var/folders/zz/demo-home"));
        // A long word is cut wherever the row ends, and goes on after the next row's indent.
        let rows = "Hermes  the key is in /Us\n        ers/someone/key.txt";
        assert_eq!(leaks(rows, &private), Vec::<String>::new());
        assert_eq!(screen_leaks(rows, &private), ["a home folder path"]);
        assert_eq!(
            screen_leaks("Hermes  done\n        and nothing else", &private),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_wide_character_takes_two_cells() {
        let shown = screen(2, 10, "a\u{4e16}b".as_bytes());
        let image = svg("wide", &shown);
        assert!(image.contains(r#"textLength="36""#), "{image}");
    }

    #[test]
    fn the_cast_holds_one_screen_per_step_at_made_up_times() {
        let screens = [screen(3, 10, b"one"), screen(3, 10, b"one\r\ntwo")];
        let text = cast(10, 3, &screens);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0], r#"{"version": 2, "width": 10, "height": 3}"#);
        let event = |line: &str| serde_json::from_str::<serde_json::Value>(line).expect("event");
        assert_eq!(event(lines[1])[0], 0.0);
        assert_eq!(event(lines[1])[1], "o");
        assert!(event(lines[1])[2].as_str().expect("data").contains("one"));
        assert_eq!(event(lines[2])[0], 2.0);
        assert!(event(lines[2])[2].as_str().expect("data").contains("two"));
        assert_eq!(event(lines[3]), serde_json::json!([6.0, "o", ""]));
        assert_eq!(text, cast(10, 3, &screens));
    }

    #[test]
    fn private_and_changing_text_is_named_by_kind() {
        let home = Path::new("/var/folders/zz/demo-home");
        let mut private = private_text(home);
        private.insert("avery".to_string(), "the user name".to_string());
        private.insert("workbox".to_string(), "the host name".to_string());
        let found = |text: &str| leaks(text, &private);
        assert_eq!(
            found("a clean screen · ctx 1% · <tmp>/notes.txt"),
            Vec::<String>::new()
        );
        assert_eq!(
            found("cwd /Users/avery/src"),
            ["a home folder path", "the user name"]
        );
        assert_eq!(found("/home/build"), ["a home folder path"]);
        assert_eq!(found("see /tmp/x and /private/y"), ["a temporary path"]);
        assert!(
            found("/var/folders/zz/demo-home/config.toml").contains(&"a local path".to_string())
        );
        assert_eq!(found("http://127.0.0.1:4010"), ["a loopback address"]);
        assert_eq!(found("SENTINEL-access"), ["a sign-in token"]);
        assert_eq!(
            found("Bearer SENTINEL-access"),
            ["a sign-in header", "a sign-in token"]
        );
        assert_eq!(found("on workbox today"), ["the host name"]);
        // A name inside a longer word is not that name.
        assert_eq!(found("the workboxes and the bravery"), Vec::<String>::new());
        assert_eq!(found("at 2026-10-24"), ["a date"]);
        assert_eq!(found("at 03:44:05"), ["a time of day"]);
        assert_eq!(found("ratio 3:4 and 60 s"), Vec::<String>::new());
    }

    #[test]
    fn a_process_id_counts_only_as_a_number_of_its_own() {
        assert_eq!(pid_leaks("pid 4242 exited", &[4242]), ["a process id"]);
        assert_eq!(pid_leaks("took 14242 ms", &[4242]), Vec::<String>::new());
        assert_eq!(pid_leaks("nothing here", &[4242, 0]), Vec::<String>::new());
        // A short id would match a count that is on the screen anyway.
        assert_eq!(pid_leaks("ctx 1% and 60 s", &[1, 60]), Vec::<String>::new());
    }

    #[test]
    fn arguments_choose_what_is_rendered_and_where() {
        let parse = |args: &[&str]| Options::parse(args.iter().map(|arg| (*arg).to_string()));
        let options = parse(&[]).expect("defaults").expect("options");
        assert!(!options.check && !options.list && options.only.is_empty());
        assert!(options.out.ends_with("docs/images"));
        assert!(options.fixtures.ends_with("fixtures/frames"));
        assert_eq!(options.step_limit, STEP_LIMIT);
        let options = parse(&[
            "--check",
            "--scene",
            "approval",
            "--scene",
            "subagents",
            "--out",
            "o",
            "--talaria",
            "t",
            "--gateway",
            "g",
            "--step-limit-ms",
            "1500",
        ])
        .expect("arguments")
        .expect("options");
        assert!(options.check);
        assert_eq!(options.only, ["approval", "subagents"]);
        assert_eq!(options.out, Path::new("o"));
        assert_eq!(options.talaria.as_deref(), Some(Path::new("t")));
        assert_eq!(options.gateway.as_deref(), Some(Path::new("g")));
        assert_eq!(options.step_limit, Duration::from_millis(1500));
        assert!(parse(&["--help"]).expect("help").is_none());
        assert!(
            parse(&["--frames"])
                .expect_err("unknown")
                .contains("--frames")
        );
        assert!(parse(&["--out"]).expect_err("no value").contains("--out"));
        assert!(
            parse(&["--step-limit-ms", "0"])
                .expect_err("zero")
                .contains("above 0")
        );
    }

    #[test]
    fn the_settings_take_the_clock_and_the_machine_off_the_screen() {
        let table: toml::Table = toml::from_str(CONFIG).expect("settings");
        assert_eq!(table["ui"]["reduced_motion"].as_bool(), Some(true));
        assert_eq!(table["ui"]["startup_header"].as_str(), Some("off"));
        assert_eq!(table["history"]["save"].as_bool(), Some(false));
        assert_eq!(table["terminal"]["paste_burst"].as_str(), Some("off"));
        for channel in ["bell", "desktop", "speech"] {
            assert_eq!(
                table["notifications"][channel].as_array().map(Vec::len),
                Some(0)
            );
        }
    }
}
