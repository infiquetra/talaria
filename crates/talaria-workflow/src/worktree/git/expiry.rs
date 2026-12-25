//! How long Git keeps the log entries that alone tell of a commit on no branch.
//!
//! `git gc`, which Git also starts by itself, removes the entries of a HEAD log that are older
//! than `gc.reflogExpire`, and those about commits no ref holds that are older than
//! `gc.reflogExpireUnreachable`. `gc.<pattern>.…` sets both for some logs only. A commit that no
//! log names any more is deleted soon after.

use super::join::{look, told};
use std::{path::Path, time::SystemTime};

/// Git keeps entries about commits no ref holds for 30 days. It should keep the others for 90,
/// but Git 2.50 to 2.52 mix the two up, so this stands for both limits.
const KEPT: u64 = 30 * 24 * 60 * 60;

/// The time before which Git may have removed entries from the HEAD logs of these worktrees, in
/// seconds since 1970. It is 0 when Git never removes any.
pub(super) fn forgotten_before(repo: &Path, worktrees: &[String]) -> Result<u64, String> {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let settings = Settings::read(repo, now.map_or(0, |now| now.as_secs()))
        .map_err(|e| format!("cannot read how long Git keeps its logs: {e}"))?;
    // `git gc` calls the log of the folder it runs in `HEAD`, and those of the others by their
    // worktrees.
    let others = worktrees
        .iter()
        .map(|name| settings.limit(&format!("worktrees/{name}/HEAD")));
    let limits = others.chain((!worktrees.is_empty()).then(|| settings.limit("HEAD")));
    Ok(limits.max().unwrap_or(0))
}

/// Times before which entries are removed: any entry, and one about a commit no ref holds.
type Limits = [u64; 2];

struct Settings {
    general: Limits,
    /// In the order Git tries the patterns.
    special: Vec<(String, Limits)>,
}
impl Settings {
    fn read(repo: &Path, now: u64) -> Result<Self, String> {
        let mut settings = Self {
            general: [now.saturating_sub(KEPT); 2],
            special: Vec::new(),
        };
        // Git turns a value such as `2.weeks` into a time, `never` into 0 and `now` into the
        // largest number.
        let args = [
            "config",
            "-z",
            "--type=expiry-date",
            "--get-regexp",
            r"^gc\.(.*\.)?reflogexpire(unreachable)?$",
        ];
        // Exit status 1 means no matching setting.
        if look(repo, &args)?.status.code() == Some(1) {
            return Ok(settings);
        }
        for entry in told(repo, &args)?.split('\0') {
            let Some((key, time)) = entry.split_once('\n') else {
                continue;
            };
            let time = time.parse().map_err(|_| format!("{key} is {time}"))?;
            let name = key.strip_prefix("gc.").unwrap_or(key);
            let (pattern, name) = match name.rsplit_once('.') {
                Some((pattern, name)) => (Some(pattern), name),
                None => (None, name),
            };
            let limits = match pattern {
                None => &mut settings.general,
                Some(pattern) => {
                    let known = settings.special.iter().position(|(p, _)| p == pattern);
                    let at = known.unwrap_or(settings.special.len());
                    if known.is_none() {
                        // A limit that is not set for a pattern is off, whatever the general one.
                        settings.special.push((pattern.to_owned(), [0; 2]));
                    }
                    &mut settings.special[at].1
                }
            };
            limits[usize::from(name == "reflogexpireunreachable")] = time;
        }
        Ok(settings)
    }

    /// The later of the two limits for this log. The first pattern that fits its name counts.
    fn limit(&self, log: &str) -> u64 {
        let later = |limits: &Limits| limits[0].max(limits[1]);
        let mut limit = 0;
        for (pattern, limits) in &self.special {
            // What these stand for is not worked out here, so such a pattern may fit or not.
            let unsure = pattern.contains(['[', '\\']);
            if unsure || fits(pattern, log) {
                limit = limit.max(later(limits));
                if !unsure {
                    return limit;
                }
            }
        }
        limit.max(later(&self.general))
    }
}

/// Whether `name` fits `pattern`, where `*` stands for any text, also with a `/` in it, and `?`
/// for any one byte.
fn fits(pattern: &str, name: &str) -> bool {
    let (pattern, name) = (pattern.as_bytes(), name.as_bytes());
    let (mut p, mut n) = (0, 0);
    // The last `*`, and how much of the name it and what is before it stand for.
    let mut star = None;
    while n < name.len() {
        match (pattern.get(p), star) {
            (Some(b'*'), _) => {
                star = Some((p, n));
                p += 1;
            }
            (Some(&c), _) if c == b'?' || c == name[n] => {
                p += 1;
                n += 1;
            }
            (_, Some((at, end))) => {
                star = Some((at, end + 1));
                (p, n) = (at + 1, end + 1);
            }
            (_, None) => return false,
        }
    }
    pattern[p..].iter().all(|&c| c == b'*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_fits_as_in_git() {
        let log = "worktrees/ab-0/HEAD";
        for pattern in ["*", "**", "worktrees/*", "*HEAD", "*/HEA?", "w*b*D", log] {
            assert!(fits(pattern, log), "{pattern}");
        }
        for pattern in ["", "HEAD", "refs/*", "worktrees/?/HEAD", "*head", "*HEAD?"] {
            assert!(!fits(pattern, log), "{pattern}");
        }
    }
}
