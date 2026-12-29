//! Reads the time zone of this computer once, for views that show many local times.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use talaria_core::local_zone::LocalZone;

/// Where systems keep their time zone database.
const FOLDERS: [&str; 4] = [
    "/usr/share/zoneinfo",
    "/usr/lib/zoneinfo",
    "/usr/share/lib/zoneinfo",
    "/etc/zoneinfo",
];

/// The zone that `TZ` names, else the one the system is set to.
///
/// `None` when the zone can't be read: then a caller shows no time rather than a wrong one.
#[must_use]
pub fn read() -> Option<LocalZone> {
    let folders = std::env::var_os("TZDIR")
        .map(PathBuf::from)
        .into_iter()
        .chain(FOLDERS.map(PathBuf::from))
        .collect::<Vec<_>>();
    read_in(
        std::env::var_os("TZ"),
        &folders,
        Path::new("/etc/localtime"),
    )
}

fn read_in(name: Option<OsString>, folders: &[PathBuf], system: &Path) -> Option<LocalZone> {
    let Some(name) = name else {
        return match std::fs::read(system) {
            Ok(bytes) => LocalZone::from_file(&bytes),
            // A system without this file runs in UTC.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(LocalZone::utc()),
            Err(_) => None,
        };
    };
    let name = name.into_string().ok()?;
    let name = name.strip_prefix(':').unwrap_or(&name);
    if matches!(name, "" | "UTC" | "GMT" | "Etc/UTC") {
        return Some(LocalZone::utc());
    }
    let path = Path::new(name);
    let file = if path.is_absolute() {
        std::fs::read(path).ok()
    } else if path
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
    {
        folders
            .iter()
            .find_map(|folder| std::fs::read(folder.join(path)).ok())
    } else {
        None
    };
    match file {
        Some(bytes) => LocalZone::from_file(&bytes),
        None => LocalZone::from_rule(name),
    }
}

#[cfg(test)]
mod tests {
    use super::read_in;
    use std::path::{Path, PathBuf};
    use talaria_core::local_zone::LocalZone;

    /// A zone file with one offset and no change.
    fn file(offset: i32) -> Vec<u8> {
        let mut out = b"TZif".to_vec();
        out.extend([0; 16]);
        for count in [0_u32, 0, 0, 0, 1, 4] {
            out.extend(count.to_be_bytes());
        }
        out.extend(offset.to_be_bytes());
        out.extend([0, 0]);
        out.extend(b"ABC\0");
        out
    }

    fn offset(name: Option<&str>, folder: &Path) -> Option<i32> {
        read_in(
            name.map(Into::into),
            &[PathBuf::from("/nowhere"), folder.to_path_buf()],
            &folder.join("localtime"),
        )
        .map(|zone| zone.offset_at(0))
    }

    #[test]
    fn the_named_zone_wins_and_an_unknown_one_is_no_zone() {
        let folder = tempfile::tempdir().expect("a folder");
        let folder = folder.path();
        assert_eq!(offset(None, folder), Some(0), "no system zone is UTC");
        std::fs::create_dir(folder.join("Asia")).expect("a folder");
        std::fs::write(folder.join("Asia/Kolkata"), file(19_800)).expect("a file");
        std::fs::write(folder.join("localtime"), file(3_600)).expect("a file");
        assert_eq!(offset(None, folder), Some(3_600));
        assert_eq!(offset(Some("Asia/Kolkata"), folder), Some(19_800));
        assert_eq!(offset(Some(":Asia/Kolkata"), folder), Some(19_800));
        let absolute = folder.join("Asia/Kolkata");
        assert_eq!(offset(absolute.to_str(), folder), Some(19_800));
        assert_eq!(offset(Some("EST5"), folder), Some(-18_000));
        for name in ["", "UTC", "GMT"] {
            assert_eq!(offset(Some(name), folder), Some(0), "{name}");
        }
        assert_eq!(offset(Some("Mars/Olympus"), folder), None);
        assert_eq!(offset(Some("../localtime"), folder), None);
        std::fs::write(folder.join("localtime"), b"no zone").expect("a file");
        assert_eq!(offset(None, folder), None);
        assert!(super::read().is_none_or(|zone: LocalZone| zone.offset_at(0).abs() < 86_400));
    }
}
