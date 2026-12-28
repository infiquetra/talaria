//! A whole screen beside the person's own one, for a command that shows one thing and ends.

use std::io;

use ratatui::backend::{Backend, CrosstermBackend};
use ratatui::buffer::{Buffer, Cell, CellWidth};
use ratatui::layout::Rect;

use super::{ALTERNATE_ON, CLEAR_SCREEN, HIDE_CURSOR, RestoreLink};

/// The alternate screen, from opening to closing. The main screen, its cursor and its
/// scrollback stay untouched below it.
///
/// `TerminalGuard` restores the terminal through the shared link on every way out, a panic
/// included; closing does the same at once.
pub struct FullScreen<W: io::Write> {
    out: W,
    link: RestoreLink,
    area: Rect,
    previous: Buffer,
    /// The next frame clears the screen before it paints.
    clear: bool,
}

impl<W: io::Write> FullScreen<W> {
    /// Show an empty screen of this size, in columns and rows.
    pub fn open(mut out: W, size: (u16, u16), link: RestoreLink) -> io::Result<Self> {
        {
            // Set before the first byte: a write that fails halfway is undone as well.
            let mut state = link.lock();
            state.active = true;
            state.overlay_open = true;
            state.placed = true;
            state.anchored = false;
        }
        let area = Rect::new(0, 0, size.0, size.1);
        out.write_all(&[ALTERNATE_ON, HIDE_CURSOR].concat())?;
        Ok(Self {
            out,
            link,
            area,
            previous: Buffer::empty(area),
            clear: true,
        })
    }

    /// The window has another size now.
    pub fn resize(&mut self, cols: u16, rows: u16) {
        self.area = Rect::new(0, 0, cols, rows);
        self.clear = true;
    }

    /// Paint a frame, writing only what changed.
    pub fn draw(&mut self, render: impl FnOnce(Rect, &mut Buffer)) -> io::Result<()> {
        // A panic in another thread gave the screen back already.
        if self.link.is_restore_claimed() {
            return Ok(());
        }
        let mut frame = Buffer::empty(self.area);
        render(self.area, &mut frame);
        if !self.clear && frame == self.previous {
            return Ok(());
        }
        let mut bytes = Vec::new();
        if self.clear {
            bytes.extend_from_slice(CLEAR_SCREEN);
            self.previous = Buffer::empty(self.area);
        }
        paint(&mut bytes, self.previous.diff(&frame))?;
        self.out.write_all(&bytes)?;
        self.out.flush()?;
        self.previous = frame;
        self.clear = false;
        Ok(())
    }

    /// Give the main screen back.
    pub fn close(mut self) -> io::Result<()> {
        self.link.restore_into(&mut self.out).map(drop)
    }
}

/// Write the changed cells.
///
/// Terminals disagree on how wide a sign with a variation selector is, and some go on two
/// columns but leave the old character in the second one. So its columns are cleared before it
/// is written, and nothing is written behind it without moving there.
fn paint(bytes: &mut Vec<u8>, changed: Vec<(u16, u16, &Cell)>) -> io::Result<()> {
    let mut cleared: Vec<(u16, u16, Cell)> = Vec::new();
    let mut cells = Vec::with_capacity(changed.len());
    for (x, y, cell) in changed {
        let second_column = cleared.last().is_some_and(|(last, row, _)| {
            // The last cleared column belongs to the sign before this cell.
            (*last, *row) == (x, y)
        });
        if second_column {
            continue;
        }
        let width = cell.symbol().cell_width();
        if width > 1 && cell.symbol().contains('\u{fe0f}') {
            let mut blank = cell.clone();
            blank.set_symbol(" ");
            cleared.extend((x..x + width).map(|x| (x, y, blank.clone())));
        }
        cells.push((x, y, cell));
    }
    let mut backend = CrosstermBackend::new(bytes);
    if !cleared.is_empty() {
        backend.draw(cleared.iter().map(|(x, y, cell)| (*x, *y, cell)))?;
    }
    backend.draw(cells.into_iter())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(bytes: &[u8]) -> vt100::Parser {
        let mut terminal = vt100::Parser::new(4, 20, 50);
        terminal.process(b"old one\r\nold two\r\n$ ");
        terminal.process(bytes);
        terminal
    }

    #[test]
    fn a_full_screen_covers_the_main_one_and_gives_it_back() {
        let mut out = Vec::new();
        let link = RestoreLink::detached();
        let mut screen = FullScreen::open(&mut out, (20, 4), link.clone()).unwrap();
        screen
            .draw(|_, buf| {
                buf.set_string(0, 0, "played", ratatui::style::Style::default());
            })
            .unwrap();
        screen.resize(10, 2);
        screen
            .draw(|area, buf| {
                assert_eq!(area, Rect::new(0, 0, 10, 2));
                buf.set_string(0, 1, "smaller", ratatui::style::Style::default());
            })
            .unwrap();
        let open = screen.out.clone();
        let open = shown(&open);
        assert!(open.screen().alternate_screen() && open.screen().hide_cursor());
        assert_eq!(open.screen().contents().trim(), "smaller");
        screen.close().unwrap();
        let closed = shown(&out);
        assert!(!closed.screen().alternate_screen() && !closed.screen().hide_cursor());
        assert_eq!(closed.screen().contents(), "old one\nold two\n$ ");
        assert_eq!(closed.screen().cursor_position(), (2, 2));
        assert!(!link.restore_into(&mut Vec::new()).unwrap());
    }

    #[test]
    fn an_unchanged_frame_writes_nothing_and_a_restored_screen_is_left_alone() {
        let mut out = Vec::new();
        let link = RestoreLink::detached();
        let mut screen = FullScreen::open(&mut out, (20, 4), link.clone()).unwrap();
        let paint = |_: Rect, buf: &mut Buffer| {
            buf.set_string(0, 0, "played", ratatui::style::Style::default());
        };
        screen.draw(paint).unwrap();
        let written = screen.out.len();
        screen.draw(paint).unwrap();
        assert_eq!(screen.out.len(), written);
        let mut restored = Vec::new();
        assert!(link.restore_on_panic(&mut restored));
        assert!(!restored.is_empty());
        screen.resize(5, 2);
        screen.draw(paint).unwrap();
        assert_eq!(screen.out.len(), written);
    }

    /// Some terminals go on two columns after such a sign and leave the old character in the
    /// second one. So the bytes must clear both columns first, and place what follows.
    #[test]
    fn a_sign_with_a_variation_selector_leaves_nothing_of_the_old_row() {
        let mut out = Vec::new();
        let mut screen = FullScreen::open(&mut out, (20, 4), RestoreLink::detached()).unwrap();
        let mut paint = |text: &'static str| {
            let from = screen.out.len();
            screen
                .draw(|_, buf| {
                    buf.set_string(0, 1, text, ratatui::style::Style::default());
                })
                .unwrap();
            String::from_utf8(screen.out[from..].to_vec()).unwrap()
        };
        paint("12.4567");
        let bytes = paint("1\u{26a0}\u{fe0f}4567");
        let cleared = bytes
            .find("\x1b[2;2H  ")
            .unwrap_or_else(|| panic!("{bytes:?}"));
        let sign = bytes
            .find("\x1b[2;2H\u{26a0}\u{fe0f}")
            .unwrap_or_else(|| panic!("{bytes:?}"));
        assert!(cleared < sign, "{bytes:?}");
        assert!(!bytes.contains("\u{fe0f} "), "{bytes:?}");
        // The next change of the same row finds the second column empty.
        assert_eq!(paint("1\u{26a0}\u{fe0f}4568").matches('8').count(), 1);
    }
}
