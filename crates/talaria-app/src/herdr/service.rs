//! Atomic, owner-private seat sidecar writer (`~/.talaria/seats/<id>.json`).
//!
//! Legacy pre-`hc` `herdr agent list` / `herdr agent get` subprocess polling is retired.
//! This module writes one-way JSON status snapshots and opens no inbound socket or listener.

use std::fs::File;
use std::io::{self, ErrorKind, Read, Write};
use std::path::Path;

use rustix::fd::OwnedFd;
use rustix::fs::{
    AtFlags, FileType, FlockOperation, Mode, OFlags, fchmod, flock, fstat, mkdirat, open, openat,
    renameat, statat, unlinkat,
};
use rustix::io::Errno;
use talaria_core::SeatState;
use talaria_core::seat_status::{SeatActiveCard, SeatSidecarRecord, ValidatedTerminalId};
use talaria_core::session::PromptCell;

/// One-way writer for `~/.talaria/seats/<sanitized-id>.json`.
///
/// The seats directory is opened without following symlinks and enforced at mode `0700`.
/// Every record is written to a private (`0600`) temporary file in the same directory and
/// atomically renamed into place, refusing symbolic links at both directory and file levels.
/// Clean exit or drop removes only this seat's own regular file.
#[derive(Debug)]
pub struct SeatSidecar {
    seats_dir: OwnedFd,
    terminal_id: ValidatedTerminalId,
    file_name: String,
    pid: u32,
    published_identity: Option<(u64, u64, u64)>,
    seq: u64,
}

impl SeatSidecar {
    /// Prepare a seat sidecar writer under `<home>/.talaria/seats/<sanitized-id>.json`.
    ///
    /// Returns `Ok(None)` without touching the filesystem when reporting is disabled,
    /// `HC_TERMINAL_ID` is absent, or the identifier fails validation.
    /// Returns `Err` if `.talaria`, `.talaria/seats`, or the target file is a symlink or
    /// non-regular file.
    pub fn open(home: &Path, terminal_id: Option<&str>, enabled: bool) -> io::Result<Option<Self>> {
        if !enabled {
            return Ok(None);
        }
        let Some(terminal_id) = terminal_id.and_then(ValidatedTerminalId::parse) else {
            return Ok(None);
        };

        let dir_flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
        let home_fd = open(home, dir_flags, Mode::empty()).map_err(io::Error::from)?;
        let talaria_fd = open_or_create_dir(&home_fd, ".talaria", Mode::RWXU)?;
        let seats_dir = open_or_create_dir(&talaria_fd, "seats", Mode::RWXU)?;
        fchmod(&seats_dir, Mode::RWXU).map_err(io::Error::from)?;

        let file_name = format!("{}.json", terminal_id.file_stem());
        ensure_absent_or_regular(&seats_dir, &file_name)?;

        Ok(Some(Self {
            seats_dir,
            terminal_id,
            file_name,
            pid: std::process::id(),
            published_identity: None,
            seq: 0,
        }))
    }

    /// Atomically publish a version 1 seat snapshot for this terminal from an optional prompt cell.
    pub fn publish(
        &mut self,
        state: SeatState,
        session_id: Option<&str>,
        flight_id: Option<&str>,
        prompt: Option<&PromptCell>,
        updated_at_ms: u64,
    ) -> io::Result<()> {
        let card = prompt.cloned().map(SeatActiveCard::Prompt);
        self.publish_card(state, session_id, flight_id, card.as_ref(), updated_at_ms)
    }

    /// Atomically publish a version 1 seat snapshot for this terminal from an active terminal card.
    pub fn publish_card(
        &mut self,
        state: SeatState,
        session_id: Option<&str>,
        flight_id: Option<&str>,
        card: Option<&SeatActiveCard>,
        updated_at_ms: u64,
    ) -> io::Result<()> {
        self.publish_card_with_focus(state, session_id, flight_id, card, true, updated_at_ms)
    }

    /// Atomically publish a version 1 seat snapshot for this terminal from an active terminal card
    /// and whether that card currently owns keyboard focus.
    pub fn publish_card_with_focus(
        &mut self,
        state: SeatState,
        session_id: Option<&str>,
        flight_id: Option<&str>,
        card: Option<&SeatActiveCard>,
        accepts_keys: bool,
        updated_at_ms: u64,
    ) -> io::Result<()> {
        ensure_absent_or_regular(&self.seats_dir, &self.file_name)?;

        let record = SeatSidecarRecord::build_for_card_with_focus(
            &self.terminal_id,
            self.pid,
            session_id,
            flight_id,
            state,
            card,
            accepts_keys,
            updated_at_ms,
        );
        let mut bytes = serde_json::to_vec(&record)
            .map_err(|error| io::Error::new(ErrorKind::InvalidData, error))?;
        bytes.push(b'\n');

        let (tmp_name, fd) = self.create_temp_file()?;
        let write_result = (|| -> io::Result<(u64, u64, u64)> {
            fchmod(&fd, Mode::RUSR | Mode::WUSR).map_err(io::Error::from)?;
            let tmp_stat = fstat(&fd).map_err(io::Error::from)?;
            let (dev, ino) = stat_inode(&tmp_stat);
            let mut file = File::from(fd);
            file.write_all(&bytes)?;
            file.flush()?;
            drop(file);
            let _lock = DirLock::acquire(&self.seats_dir)?;
            ensure_absent_or_regular(&self.seats_dir, &self.file_name)?;
            renameat(&self.seats_dir, &tmp_name, &self.seats_dir, &self.file_name)
                .map_err(io::Error::from)?;
            Ok((dev, ino, bytes.len() as u64))
        })();

        match write_result {
            Ok(identity) => {
                self.published_identity = Some(identity);
                Ok(())
            }
            Err(error) => {
                let _ = unlinkat(&self.seats_dir, &tmp_name, AtFlags::empty());
                Err(error)
            }
        }
    }

    /// Remove this seat's own sidecar file on clean terminal teardown only if it is still
    /// the exact regular file owned by this writer (matching inode, size, PID, and terminal ID).
    pub fn remove(&mut self) {
        let Some((expected_dev, expected_ino, expected_len)) = self.published_identity.take()
        else {
            return;
        };
        let Ok(_lock) = DirLock::acquire(&self.seats_dir) else {
            return;
        };
        if self.still_owns_file(expected_dev, expected_ino, expected_len) {
            let _ = unlinkat(&self.seats_dir, &self.file_name, AtFlags::empty());
        }
    }

    fn still_owns_file(&self, expected_dev: u64, expected_ino: u64, expected_len: u64) -> bool {
        let Ok(fd) = openat(
            &self.seats_dir,
            &self.file_name,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        ) else {
            return false;
        };
        let Ok(opened_stat) = fstat(&fd) else {
            return false;
        };
        let opened_len = u64::try_from(opened_stat.st_size).ok();
        if FileType::from_raw_mode(opened_stat.st_mode) != FileType::RegularFile
            || stat_inode(&opened_stat) != (expected_dev, expected_ino)
            || opened_len != Some(expected_len)
        {
            return false;
        }
        let mut bytes = Vec::with_capacity(usize::try_from(expected_len).unwrap_or(0));
        if File::from(fd)
            .take(expected_len.saturating_add(1))
            .read_to_end(&mut bytes)
            .is_err()
        {
            return false;
        }
        if bytes.len() as u64 != expected_len {
            return false;
        }
        let Ok(record) = serde_json::from_slice::<SeatSidecarRecord>(&bytes) else {
            return false;
        };
        if record.pid != self.pid || record.terminal_id != self.terminal_id.raw() {
            return false;
        }
        statat(&self.seats_dir, &self.file_name, AtFlags::SYMLINK_NOFOLLOW).is_ok_and(|stat| {
            FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile
                && stat_inode(&stat) == (expected_dev, expected_ino)
        })
    }

    fn create_temp_file(&mut self) -> io::Result<(String, OwnedFd)> {
        let pid = std::process::id();
        let flags =
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let mode = Mode::RUSR | Mode::WUSR;
        for _ in 0..64 {
            self.seq = self.seq.wrapping_add(1);
            let name = format!(".{}.{pid}.{}.tmp", self.terminal_id.file_stem(), self.seq);
            match openat(&self.seats_dir, &name, flags, mode) {
                Ok(fd) => return Ok((name, fd)),
                Err(Errno::EXIST) => continue,
                Err(error) => return Err(io::Error::from(error)),
            }
        }
        Err(io::Error::new(
            ErrorKind::AlreadyExists,
            "could not allocate temporary seat sidecar file",
        ))
    }
}

impl Drop for SeatSidecar {
    fn drop(&mut self) {
        self.remove();
    }
}

/// Exclusive advisory lock on the seats directory open file description, serializing
/// check-and-rename publications against check-and-unlink cleanups across threads and processes
/// without creating extra files inside `~/.talaria/seats/`.
struct DirLock<'a>(&'a OwnedFd);

impl<'a> DirLock<'a> {
    fn acquire(dir: &'a OwnedFd) -> io::Result<Self> {
        loop {
            match flock(dir, FlockOperation::LockExclusive) {
                Ok(()) => return Ok(Self(dir)),
                Err(Errno::INTR) => continue,
                Err(error) => return Err(io::Error::from(error)),
            }
        }
    }
}

impl Drop for DirLock<'_> {
    fn drop(&mut self) {
        let _ = flock(self.0, FlockOperation::Unlock);
    }
}

#[allow(clippy::unnecessary_cast)]
fn stat_inode(stat: &rustix::fs::Stat) -> (u64, u64) {
    (stat.st_dev as u64, stat.st_ino as u64)
}

fn open_or_create_dir(parent: &OwnedFd, name: &str, mode: Mode) -> io::Result<OwnedFd> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    match openat(parent, name, flags, Mode::empty()) {
        Ok(fd) => Ok(fd),
        Err(Errno::NOENT) => {
            match mkdirat(parent, name, mode) {
                Ok(()) | Err(Errno::EXIST) => {}
                Err(error) => return Err(io::Error::from(error)),
            }
            openat(parent, name, flags, Mode::empty()).map_err(io::Error::from)
        }
        Err(error) => Err(io::Error::from(error)),
    }
}

fn ensure_absent_or_regular(dir: &OwnedFd, name: &str) -> io::Result<()> {
    match statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(stat) => {
            if FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile {
                Ok(())
            } else {
                Err(io::Error::new(
                    ErrorKind::PermissionDenied,
                    "refusing to write seat sidecar over a non-regular file",
                ))
            }
        }
        Err(Errno::NOENT) => Ok(()),
        Err(error) => Err(io::Error::from(error)),
    }
}
