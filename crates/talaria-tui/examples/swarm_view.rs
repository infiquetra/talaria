//! Watch a swarm that has run before, in the run view itself, without a gateway or a model.
//!
//! ```text
//! cargo run -p talaria-tui --example swarm_view                  # the recorded swarm
//! cargo run -p talaria-tui --example swarm_view -- RUN_FOLDER    # a run of your own
//! ```
//!
//! The run goes on by itself, a step every two seconds, and every key of the run view works. `n`
//! goes one step on, `h` holds the run and lets it go again, `N` goes to its end, and Ctrl+C
//! leaves. Nothing is started or stopped by it.
//!
//! `--interval-ms N` sets the pace, and `--theme NAME` takes one of Talaria's own themes.
//! `--print 120x40` writes each step as text and leaves.

use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind};
use ratatui::{buffer::Buffer, layout::Rect};
use std::{
    error::Error,
    io,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::mpsc::{self, RecvTimeoutError},
    time::{Duration, Instant},
};
use talaria_tui::{
    keys::{Key, KeyMap},
    terminal::{InlineTerminal, TerminalGuard, probe_startup, spawn_input, terminal_size},
    theme::{
        self, ColorDepth, DepthSource, Motion, MotionSource, Polarity, PolaritySource,
        TerminalColors, ThemeInputs,
        surfaces::{ViewStyles, tokens},
    },
    workflow_view::{SwarmMotions, WorkflowView, key_input},
};
use talaria_workflow::{
    journal::{JournalReader, Manifest, RecordLine, RunDir},
    progress::{ProgressInput, ProgressKey, ProgressState, RunProgress, update},
    swarm::board::{self, Line},
};

/// How often a replay looks at the clock.
const TICK_MS: i64 = 250;

#[path = "../../talaria-workflow/tests/support/swarm_story.rs"]
mod swarm_story;

/// The files of a run, and how much of them there was at each step.
struct Recording {
    manifest: Manifest,
    board: Vec<Line>,
    journal: Vec<RecordLine>,
    steps: Vec<Step>,
}

struct Step {
    at_ms: i64,
    board: usize,
    journal: usize,
}

impl Recording {
    fn built_in() -> Self {
        let story = swarm_story::shutdown();
        let steps = story.moments.iter().map(|moment| Step {
            at_ms: moment.at_ms,
            board: moment.board,
            journal: moment.journal,
        });
        Self {
            steps: steps.collect(),
            manifest: story.manifest,
            board: story.board,
            journal: story.journal,
        }
    }

    fn open(folder: &Path) -> Result<Self, Box<dyn Error>> {
        let run = RunDir::open(folder)?;
        let (journal, _) = JournalReader::read_from(&folder.join("journal.jsonl"), 0)?;
        let (board, _) = board::read_from(&folder.join(board::FILE), 0)?;
        if board.is_empty() {
            return Err("this run has no swarm".into());
        }
        // A line has no time of its own. It was written when the turn it follows had ended.
        let progress = RunProgress::from_records(run.manifest(), &journal);
        let mut steps: Vec<Step> = Vec::new();
        for (index, line) in board.iter().enumerate() {
            let at_ms = progress.board_time(line.swarm, line.after.as_deref());
            let last = steps.last().map_or(0, |step| step.at_ms);
            let at_ms = at_ms.unwrap_or(last).max(last);
            if steps.last().is_none_or(|step| step.at_ms != at_ms) {
                steps.push(Step {
                    at_ms,
                    board: 0,
                    journal: journal.partition_point(|record| record.at_ms <= at_ms),
                });
            }
            if let Some(step) = steps.last_mut() {
                step.board = index + 1;
            }
        }
        steps.push(Step {
            at_ms: journal.last().map_or(0, |record| record.at_ms),
            board: board.len(),
            journal: journal.len(),
        });
        Ok(Self {
            manifest: run.manifest().clone(),
            board,
            journal,
            steps,
        })
    }
}

/// The run view of a recording that is played.
struct Player {
    recording: Recording,
    state: ProgressState,
    step: usize,
    styles: ViewStyles,
    keys: KeyMap,
}

impl Player {
    fn new(recording: Recording, styles: ViewStyles) -> Self {
        let progress = RunProgress::from_records(&recording.manifest, &[]);
        let mut player = Self {
            state: ProgressState::new(progress),
            recording,
            step: 0,
            styles,
            keys: KeyMap::defaults(),
        };
        update(&mut player.state, ProgressInput::Connected(true));
        player.show(None);
        player
    }

    /// Give the view what was written between two steps, as Talaria does for a live run.
    fn show(&mut self, before: Option<usize>) {
        let Some(now) = self.recording.steps.get(self.step) else {
            return;
        };
        let now_ms = now.at_ms;
        update(&mut self.state, ProgressInput::Clock { now_ms });
        let before = before.map(|step| &self.recording.steps[step]);
        let (board, journal) = before.map_or((0, 0), |step| (step.board, step.journal));
        let records = self.recording.journal[journal..now.journal].to_vec();
        update(&mut self.state, ProgressInput::Journal(records));
        let lines = self.recording.board[board..now.board].to_vec();
        update(
            &mut self.state,
            ProgressInput::Board(Ok((lines, now.board as u64))),
        );
    }

    fn is_at_the_end(&self) -> bool {
        self.step + 1 >= self.recording.steps.len()
    }

    fn go_on(&mut self) {
        if !self.is_at_the_end() {
            self.step += 1;
            self.show(Some(self.step - 1));
        }
    }

    fn press(&mut self, key: ProgressKey) {
        let effects = update(&mut self.state, ProgressInput::Key(key));
        if !effects.is_empty() {
            self.state.footer = Some("This run was recorded: nothing happens here.".into());
        }
    }

    fn tick(&mut self) {
        let now_ms = self.state.now_ms + TICK_MS;
        update(&mut self.state, ProgressInput::Clock { now_ms });
    }

    fn draw(&self, moved: Option<f64>, area: Rect, buffer: &mut Buffer) {
        let (theme, styles) = (self.styles.workflow_theme(), &self.styles);
        WorkflowView::render_moving(area, buffer, &self.state, &theme, styles, &self.keys, moved);
        self.styles
            .finish(area, buffer, tokens::LIST_BACKGROUND, true);
    }
}

fn print(player: &mut Player, area: Rect) {
    loop {
        let mut buffer = Buffer::empty(area);
        player.draw(None, area, &mut buffer);
        println!("step {}", player.step);
        for y in area.top()..area.bottom() {
            let row: String = (area.left()..area.right())
                .map(|x| buffer[(x, y)].symbol())
                .collect();
            println!("{}", row.trim_end());
        }
        if player.is_at_the_end() {
            return;
        }
        player.go_on();
    }
}

fn play(player: &mut Player, pace: Duration) -> Result<(), Box<dyn Error>> {
    let guard = TerminalGuard::acquire()?;
    let probe = probe_startup(Duration::from_millis(200))?;
    let mut terminal = InlineTerminal::new(io::stdout(), terminal_size()?, 1, probe, guard.link())?;
    let (sender, receiver) = mpsc::channel();
    let input = spawn_input(move |event| sender.send(event).is_ok());
    terminal.open_overlay()?;
    let mut is_held = false;
    let mut next = Instant::now() + pace;
    let mut motions = SwarmMotions::default();
    let mut tick = Instant::now();
    while !player.state.closed {
        let area = terminal.screen_area();
        let now = Instant::now();
        let moved = motions.frame(&player.state, Motion::Full, now);
        terminal.draw_navigation_overlay(true, |area, buffer| player.draw(moved, area, buffer))?;
        // The recorded run waits while its rounds are replayed.
        let replays = player.state.swarm.replays();
        let is_playing = !is_held && !replays && !player.is_at_the_end();
        let due = if replays {
            Some(tick + Duration::from_millis(TICK_MS as u64))
        } else {
            is_playing.then_some(next)
        };
        let due = due.into_iter().chain(motions.next_wake(now)).min();
        let wait = due.map_or(Duration::from_secs(60), |due| {
            due.saturating_duration_since(Instant::now())
        });
        match receiver.recv_timeout(wait) {
            Ok(Event::Key(key)) if key.kind != KeyEventKind::Release => match key.code {
                KeyCode::Char('c') if key.modifiers == KeyModifiers::CONTROL => break,
                KeyCode::Char('n') => player.go_on(),
                KeyCode::Char('N') => {
                    while !player.is_at_the_end() {
                        player.go_on();
                    }
                }
                KeyCode::Char('h') => {
                    is_held = !is_held;
                    next = Instant::now() + pace;
                }
                _ => {
                    if let Some(key) = key_input(&player.keys, Key::from(key), &player.state) {
                        player.press(WorkflowView::route_key(&player.state, area, key));
                    }
                }
            },
            Ok(Event::Mouse(mouse)) => {
                let key = match mouse.kind {
                    MouseEventKind::ScrollUp => Some(ProgressKey::Up),
                    MouseEventKind::ScrollDown => Some(ProgressKey::Down),
                    MouseEventKind::Down(MouseButton::Left) => {
                        WorkflowView::click(&player.state, area, mouse.column, mouse.row)
                    }
                    _ => None,
                };
                if let Some(key) = key {
                    player.press(WorkflowView::route_key(&player.state, area, key));
                }
            }
            Ok(Event::Resize(columns, rows)) => terminal.resize(columns, rows)?,
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) if replays => {
                if tick.elapsed() >= Duration::from_millis(TICK_MS as u64) {
                    player.tick();
                    tick = Instant::now();
                }
                next = Instant::now() + pace;
            }
            Err(RecvTimeoutError::Timeout) if is_playing && Instant::now() >= next => {
                player.go_on();
                next = Instant::now() + pace;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    drop(input);
    terminal.restore()?;
    Ok(())
}

fn styles(name: &str) -> Option<ViewStyles> {
    let file = talaria_app::theme_file::builtin(name)?;
    let inputs = ThemeInputs {
        skin: None,
        skipped: &[],
        follow_hermes_skin: false,
        polarity: (Polarity::Dark, PolaritySource::Config),
        depth: (ColorDepth::TrueColor, DepthSource::Config),
        motion: (Motion::Full, MotionSource::Default),
        terminal: TerminalColors::default(),
    };
    let resolved = theme::resolve_with_theme_file(&inputs, Some(&file));
    Some(resolved.theme.views)
}

fn size(text: &str) -> Option<Rect> {
    let (width, height) = text.split_once('x')?;
    Some(Rect::new(0, 0, width.parse().ok()?, height.parse().ok()?))
}

fn run() -> Result<(), Box<dyn Error>> {
    let mut pace = Duration::from_secs(2);
    let mut frames = None;
    let mut look = "terminal".to_owned();
    let mut folder: Option<PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--interval-ms" => {
                let number = args.next().and_then(|number| number.parse().ok());
                pace = Duration::from_millis(number.ok_or("--interval-ms needs a number")?);
            }
            "--theme" => look = args.next().ok_or("--theme needs a name")?,
            "--print" => {
                let area = args.next().as_deref().and_then(size);
                frames = Some(area.ok_or("--print needs a size such as 120x40")?);
            }
            option if option.starts_with('-') => return Err(format!("unknown option {arg}").into()),
            _ if folder.is_some() => return Err("one run folder at a time".into()),
            _ => folder = Some(arg.into()),
        }
    }
    let recording = match folder {
        Some(folder) => Recording::open(&folder)?,
        None => Recording::built_in(),
    };
    let styles = styles(&look).ok_or("Talaria has no theme with that name")?;
    let mut player = Player::new(recording, styles);
    match frames {
        Some(area) => print(&mut player, area),
        None => play(&mut player, pace)?,
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("swarm_view: {error}");
            ExitCode::FAILURE
        }
    }
}
