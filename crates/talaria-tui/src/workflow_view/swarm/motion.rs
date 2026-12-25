//! How far the dots are that show new work and results on their way.
use super::Tab;
use crate::theme::Motion;
use std::time::{Duration, Instant};
use talaria_workflow::progress::live::ProgressState;

/// How long a dot is on its way.
const TIME: Duration = Duration::from_millis(600);
const FRAME: Duration = Duration::from_millis(50);
/// A step that is older when the screen first sees it stays still.
const FRESH_MS: u64 = 1_000;

/// Times the latest step of a swarm. The state says what moves, and only the screen knows how far
/// it is, so nothing else has to change for a frame.
#[derive(Debug, Default)]
pub struct Motions {
    /// The step that was drawn last, by its run.
    seen: Option<(String, u64)>,
    began: Option<Instant>,
}

impl Motions {
    /// How far the latest step is in this frame, from 0 to 1, or `None` when nothing moves.
    pub fn frame(&mut self, state: &ProgressState, motion: Motion, now: Instant) -> Option<f64> {
        let Some(step) = state.swarm.moves() else {
            self.began = None;
            return None;
        };
        let run = &state.progress.run.run_id;
        let is_seen = |(seen, id): &(String, u64)| seen == run && *id == step.id;
        if !self.seen.as_ref().is_some_and(is_seen) {
            self.seen = Some((run.clone(), step.id));
            let is_fresh = state.now_ms.abs_diff(step.at_ms) < FRESH_MS;
            self.began = is_fresh.then_some(now);
        }
        let shows = state.swarm.tab() == Some(Tab::Swarm) && state.swarm.page.is_none();
        if motion != Motion::Full || !shows {
            self.began = None;
        }
        let passed = now.saturating_duration_since(self.began?);
        if passed >= TIME {
            self.began = None;
            return None;
        }
        Some(passed.as_secs_f64() / TIME.as_secs_f64())
    }

    /// When the next frame is due. Nothing is while nothing moves.
    pub fn next_wake(&self, now: Instant) -> Option<Instant> {
        self.began.map(|_| now + FRAME)
    }
}
