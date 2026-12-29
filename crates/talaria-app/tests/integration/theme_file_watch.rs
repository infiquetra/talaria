//! A changed theme file shows after the next key press, without a timer and without a wait.

use std::fs;
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use talaria_app::app::{ComposerDeadline, Screen, StatusHost, UserAction, View, run};
use talaria_app::appearance::{AppearanceView, LateThemeFiles, ThemeFileSession};
use talaria_app::context::ContextBlock;
use talaria_app::launch::StartMode;
use talaria_core::session::Cell;
use tokio::sync::{mpsc, oneshot};

use crate::directory_drive::{Rig, eventually, settle, within};

const RED: &str = "schema = 1\nname = 'red'\n[palette]\naccent = '#ff0000'\n";
const BLUE: &str = "schema = 1\nname = 'blue'\n[palette]\naccent = '#0000ff'\n";
const STAYS: &str = "The theme in use stays";

#[derive(Default)]
struct Seen {
    draws: usize,
    /// The name of the theme after each change of the look.
    looks: Vec<String>,
    lines: Vec<String>,
    is_open: bool,
}

type Log = Arc<Mutex<Seen>>;

/// A screen whose input is what one key press asks for. Most keys ask for nothing.
struct Window {
    log: Log,
    files: ThemeFileSession,
    late: Option<LateThemeFiles>,
}

impl ComposerDeadline for Window {
    fn tick(&mut self, _now: Instant) {}
    fn next_tick(&self) -> Option<Instant> {
        None
    }
}

impl StatusHost for Window {
    fn on_tick(&mut self, _now: Instant) {}
    fn next_wake(&self, _now: Instant) -> Option<Instant> {
        None
    }
    fn shutdown(&mut self) -> impl Future<Output = ()> + Send {
        std::future::ready(())
    }
}

impl Screen for Window {
    type Input = Vec<UserAction>;

    fn startup_theme_files(&self) -> Option<ThemeFileSession> {
        Some(self.files.clone())
    }

    fn late_theme_files(&mut self) -> Option<LateThemeFiles> {
        self.late.take()
    }

    fn appearance_changed(&mut self, view: &AppearanceView<'_>) {
        let name = view.file.and_then(|file| file.name.clone());
        let mut log = self.log.lock().unwrap();
        log.looks.push(name.unwrap_or_else(|| "none".into()));
    }

    fn commit_context(&mut self, _block: &ContextBlock) {}

    fn input(&mut self, input: Self::Input, _: &View<'_>, _: Instant) -> Vec<UserAction> {
        input
    }

    fn draw(&mut self, view: &View<'_>) {
        let mut log = self.log.lock().unwrap();
        log.draws += 1;
        log.is_open = view.session_id.is_some();
    }

    fn commit_lines(&mut self, lines: Vec<String>) {
        self.log.lock().unwrap().lines.extend(lines);
    }

    fn commit_cells(&mut self, _cells: &[Cell]) {}
    fn load_draft(&mut self, _text: &str) {}
    fn restore(&mut self) {}
}

struct Driver {
    keys: mpsc::UnboundedSender<Vec<UserAction>>,
    log: Log,
    file: PathBuf,
}

impl Driver {
    fn press(&self) {
        self.keys.send(Vec::new()).unwrap();
    }

    fn submit(&self, text: &str) {
        self.keys
            .send(vec![UserAction::Submit(text.into())])
            .unwrap();
    }

    /// Save as most editors do: write another file and move it into place.
    fn save(&self, text: &str) {
        let next = self.file.with_extension("next");
        fs::write(&next, text).unwrap();
        fs::rename(&next, &self.file).unwrap();
    }

    fn look(&self) -> String {
        let log = self.log.lock().unwrap();
        log.looks.last().cloned().unwrap_or_default()
    }

    fn count(&self, text: &str) -> usize {
        let log = self.log.lock().unwrap();
        log.lines.iter().filter(|line| line.contains(text)).count()
    }

    /// Wait until nothing is drawn any more, and count the draws.
    async fn quiet(&self) -> usize {
        let count = || self.log.lock().unwrap().draws;
        for _ in 0..20 {
            let before = count();
            settle().await;
            settle().await;
            if count() == before {
                return before;
            }
        }
        panic!("the screen is drawn again and again");
    }

    async fn shows(&self, name: &str) {
        eventually(&format!("the theme {name}"), || self.look() == name).await;
    }

    async fn says(&self, text: &str, count: usize) {
        eventually(text, || self.count(text) == count).await;
    }
}

struct Themes {
    _dir: tempfile::TempDir,
    file: PathBuf,
    files: ThemeFileSession,
}

fn themes() -> Themes {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("themes")).unwrap();
    let file = dir.path().join("themes/mine.toml");
    fs::write(&file, RED).unwrap();
    let theme = talaria_app::config::parse("[theme]\nfile = 'mine'\n")
        .config
        .theme;
    let files = ThemeFileSession::new(dir.path().join("config.toml"), theme, "fixture");
    Themes {
        _dir: dir,
        file,
        files,
    }
}

async fn drive<Fut: Future<Output = ()>>(
    themes: &Themes,
    files: ThemeFileSession,
    late: Option<LateThemeFiles>,
    script: impl FnOnce(Driver) -> Fut,
) {
    let rig = Rig::start();
    let log = Log::default();
    let mut screen = Window {
        log: log.clone(),
        files,
        late,
    };
    let (keys, inputs) = mpsc::unbounded_channel();
    let driver = Driver {
        keys: keys.clone(),
        log: log.clone(),
        file: themes.file.clone(),
    };
    let launch = rig.launch(StartMode::New);
    let ran = async {
        tokio::join!(biased; run(launch, rig.setup(), &mut screen, inputs), async {
            eventually("a session", || log.lock().unwrap().is_open).await;
            script(driver).await;
            keys.send(vec![UserAction::Quit]).unwrap();
        });
    };
    within(60, "the run", ran).await;
}

fn started(themes: &Themes) -> ThemeFileSession {
    let mut files = themes.files.clone();
    assert_eq!(files.startup(), Vec::<String>::new());
    files
}

#[tokio::test]
async fn a_changed_file_shows_after_the_next_key_and_not_before() {
    let themes = themes();
    let script = |driver: Driver| async move {
        driver.shows("red").await;
        driver.save(BLUE);
        settle().await;
        assert_eq!(driver.look(), "red", "nothing looks at the file by itself");
        driver.press();
        driver.shows("blue").await;
        assert_eq!(driver.count("theme"), 0, "a change that works says nothing");

        // The same text again, with another time and another file, changes and draws nothing.
        driver.press();
        let draws = driver.quiet().await;
        driver.save(BLUE);
        driver.press();
        assert_eq!(driver.quiet().await, draws);

        // The next key counts when it is a command too.
        driver.save(RED);
        driver.submit("/theme report");
        driver.shows("red").await;
    };
    drive(&themes, started(&themes), None, script).await;
}

#[tokio::test]
async fn a_broken_or_removed_file_keeps_the_theme_and_is_told_once() {
    let themes = themes();
    let script = |driver: Driver| async move {
        let mut told = 0;
        for text in ["schema = 999\n", "not toml at all"] {
            driver.save(text);
            for _ in 0..10 {
                driver.press();
                tokio::time::sleep(std::time::Duration::from_millis(30)).await;
            }
            told += 1;
            driver.says(STAYS, told).await;
            driver.press();
            settle().await;
            assert_eq!(driver.count(STAYS), told, "once for each version");
            assert_eq!(driver.look(), "red");
        }
        // A command is answered although the version was told before.
        let answers = driver.count("themes/mine.toml");
        driver.submit("/theme reload");
        driver.says("themes/mine.toml", answers + 1).await;
        assert_eq!(driver.count(STAYS), told);

        fs::remove_file(&driver.file).unwrap();
        driver.press();
        driver.says("themes/mine.toml is gone", 1).await;
        driver.press();
        settle().await;
        assert_eq!(driver.count("themes/mine.toml is gone"), 1);
        assert_eq!(driver.look(), "red");
        driver.save(BLUE);
        driver.press();
        driver.shows("blue").await;
    };
    drive(&themes, started(&themes), None, script).await;
}

#[tokio::test]
async fn a_disk_that_answers_late_changes_the_look_without_a_key() {
    let themes = themes();
    let (disk, late) = oneshot::channel();
    let files = started(&themes);
    let script = |driver: Driver| async move {
        driver.press();
        settle().await;
        assert_eq!(driver.look(), "", "the default look");
        assert!(disk.send((files, vec!["A late notice.".into()])).is_ok());
        driver.shows("red").await;
        driver.says("A late notice.", 1).await;
        driver.save(BLUE);
        driver.press();
        driver.shows("blue").await;
    };
    drive(&themes, themes.files.clone(), Some(late), script).await;
}

#[tokio::test]
async fn a_disk_that_never_answers_holds_neither_a_key_nor_the_end() {
    let themes = themes();
    let (disk, late) = oneshot::channel();
    let script = |driver: Driver| async move {
        driver.submit("/theme report");
        eventually("an answer", || driver.log.lock().unwrap().draws > 0).await;
    };
    let from = Instant::now();
    drive(&themes, themes.files.clone(), Some(late), script).await;
    assert!(from.elapsed().as_secs() < 5, "{:?}", from.elapsed());
    drop(disk);
}
