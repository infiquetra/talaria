//! Atomic, owner-private seat sidecar writer (`~/.talaria/seats/<id>.json`).
//!
//! Legacy pre-`hc` `herdr agent list` / `herdr agent get` subprocess polling is retired.
//! This module writes one-way JSON status snapshots and opens no inbound socket or listener.

use std::fs::File;
use std::io::{self, ErrorKind, Write};
use std::path::Path;

use rustix::fd::OwnedFd;
use rustix::fs::{
    AtFlags, FileType, Mode, OFlags, fchmod, mkdirat, open, openat, renameat, statat, unlinkat,
};
use rustix::io::Errno;
use talaria_core::SeatState;
use talaria_core::seat_status::{SeatSidecarRecord, ValidatedTerminalId};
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
    written: bool,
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
            written: false,
            seq: 0,
        }))
    }

    /// Atomically publish a version 1 seat snapshot for this terminal.
    pub fn publish(
        &mut self,
        state: SeatState,
        session_id: Option<&str>,
        flight_id: Option<&str>,
        prompt: Option<&PromptCell>,
        updated_at_ms: u64,
    ) -> io::Result<()> {
        ensure_absent_or_regular(&self.seats_dir, &self.file_name)?;

        let record = SeatSidecarRecord::build(
            &self.terminal_id,
            std::process::id(),
            session_id,
            flight_id,
            state,
            prompt,
            updated_at_ms,
        );
        let mut bytes = serde_json::to_vec(&record)
            .map_err(|error| io::Error::new(ErrorKind::InvalidData, error))?;
        bytes.push(b'\n');

        let (tmp_name, fd) = self.create_temp_file()?;
        let write_result = (|| -> io::Result<()> {
            fchmod(&fd, Mode::RUSR | Mode::WUSR).map_err(io::Error::from)?;
            let mut file = File::from(fd);
            file.write_all(&bytes)?;
            file.flush()?;
            drop(file);
            ensure_absent_or_regular(&self.seats_dir, &self.file_name)?;
            renameat(&self.seats_dir, &tmp_name, &self.seats_dir, &self.file_name)
                .map_err(io::Error::from)?;
            Ok(())
        })();

        if let Err(error) = write_result {
            let _ = unlinkat(&self.seats_dir, &tmp_name, AtFlags::empty());
            return Err(error);
        }
        self.written = true;
        Ok(())
    }

    /// Remove this seat's own sidecar file on clean terminal teardown.
    pub fn remove(&mut self) {
        if !self.written {
            return;
        }
        self.written = false;
        if is_regular_file(&self.seats_dir, &self.file_name) {
            let _ = unlinkat(&self.seats_dir, &self.file_name, AtFlags::empty());
        }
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

fn is_regular_file(dir: &OwnedFd, name: &str) -> bool {
    statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)
        .is_ok_and(|stat| FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile)
}
