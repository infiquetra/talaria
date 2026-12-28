//! Playing a recorded terminal session, and cutting a part out of it.
//!
//! The recorded output is untrusted. `terminal::RecordedScreen` turns it into plain rows of
//! text; everything here works on those rows and never on the recorded bytes.

mod clip;
mod film;
mod player;

pub use clip::{Clip, Contents, Events, cut};
pub use film::{Bookmark, Damage, Film, FilmError, Step};
pub use player::{HIDDEN, Moment, Player, PlayerKey, Stop, Timeline, clock, duration};
