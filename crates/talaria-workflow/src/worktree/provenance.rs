use crate::engine::Before;
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Component, Path, PathBuf},
};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Sidecar {
    pub call_digest: String,
    pub occurrence: u32,
    pub branch: String,
    pub base_commit: String,
    /// Set when `base_commit` has the work of other agents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<Start>,
    pub repo_root: PathBuf,
    pub base_dirty: bool,
    /// Git is still making the folder, so no agent has worked in it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub making: bool,
}

/// What a worktree starts with when its agent goes on from the work of others.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Start {
    /// The commit that work began at. What came since then is work of the run.
    pub original: String,
    /// The agents it depends on, and those that they stand on themselves.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stands_on: Vec<Before>,
    /// Those whose commits are in it.
    pub from: Vec<String>,
    /// The commits Talaria made to join them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub merges: Vec<String>,
    /// What is not in it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub without: Vec<Without>,
    /// Where several of them added text at the same place, a sentence for each document.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub both_kept: Vec<String>,
}

/// Work of an agent that another one starts without. What it says stays true when somebody took
/// that work in and changed it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Without {
    pub agent: String,
    /// What the start does not have of it, as "does not have commits of".
    pub lacks: String,
    pub why: String,
    /// The branches it is on.
    pub branches: Vec<String>,
}
impl Without {
    /// Why, and where it is.
    pub fn reason(&self) -> String {
        let why = &self.why;
        match self.branches.as_slice() {
            [] => why.clone(),
            [one] => format!("{why}, on branch {one}"),
            many => format!("{why}, on branches {}", many.join(", ")),
        }
    }

    /// What an agent is told of it.
    pub fn told(&self) -> String {
        let (agent, lacks, why) = (&self.agent, &self.lacks, self.reason());
        format!("The folder's history {lacks} \"{agent}\": {why}.")
    }
}

impl Start {
    /// What the agent and the person at the run are told, a sentence on each line.
    pub fn told(&self) -> Option<String> {
        let names: Vec<String> = self.from.iter().map(|name| format!("\"{name}\"")).collect();
        let names = match names.as_slice() {
            [first @ .., last] if !first.is_empty() => format!("{} and {last}", first.join(", ")),
            one => one.concat(),
        };
        let has = format!("The folder starts from the committed work of {names}.");
        let not = self.without.iter().map(Without::told);
        let has = (!self.from.is_empty()).then_some(has);
        let both = self.both_kept.iter().cloned();
        let all: Vec<String> = has.into_iter().chain(not).chain(both).collect();
        (!all.is_empty()).then(|| all.join("\n"))
    }

    fn valid(&self) -> bool {
        let mut commits = self.merges.iter().chain([&self.original]);
        commits.all(|id| valid_commit(id))
    }
}

impl Sidecar {
    pub fn valid_commits(&self) -> bool {
        valid_commit(&self.base_commit) && self.start.as_ref().is_none_or(Start::valid)
    }

    pub fn call(&self) -> String {
        format!("{}-{}", self.call_digest, self.occurrence)
    }

    pub fn read(path: &Path) -> Result<Self, String> {
        let data = fs::read(path).map_err(|e| e.to_string())?;
        serde_json::from_slice(&data).map_err(|e| e.to_string())
    }

    pub fn publish(&self, path: &Path) -> Result<(), String> {
        let data = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        let parent = path.parent().ok_or("provenance has no parent directory")?;
        let name = path.file_name().ok_or("provenance has no filename")?;
        // create_new protects temporary files left by a crash or another writer.
        let (temp, mut file) = (0_u64..)
            .find_map(|index| {
                let mut temporary = OsString::from(".");
                temporary.push(name);
                temporary.push(format!(".{index}.tmp"));
                let temp = parent.join(temporary);
                match OpenOptions::new().write(true).create_new(true).open(&temp) {
                    Ok(file) => Some(Ok((temp, file))),
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => None,
                    Err(e) => Some(Err(e.to_string())),
                }
            })
            .ok_or("no temporary provenance filename available")??;
        let result = (|| {
            file.write_all(&data).map_err(|e| e.to_string())?;
            file.sync_all().map_err(|e| e.to_string())?;
            drop(file);
            fs::rename(&temp, path).map_err(|e| e.to_string())?;
            File::open(parent)
                .and_then(|dir| dir.sync_all())
                .map_err(|e| e.to_string())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result
    }
}

pub(super) fn valid_digest(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(super) fn valid_commit(commit: &str) -> bool {
    matches!(commit.len(), 40 | 64) && commit.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Older Git writes raw paths into line porcelain, so newline paths are ambiguous.
pub(super) fn legacy_paths(output: &[u8], target: &Path) -> Result<Vec<Vec<u8>>, String> {
    if target.as_os_str().as_encoded_bytes().contains(&b'\n') {
        return Err(
            "this Git version needs NUL worktree inventory support for a newline in the path"
                .into(),
        );
    }
    Ok(output
        .split(|&b| b == b'\n')
        .filter_map(|entry| entry.strip_prefix(b"worktree "))
        .map(<[u8]>::to_vec)
        .collect())
}

/// Resolve the existing prefix, including symlinks, without requiring the leaf to exist.
pub(super) fn canonical(path: &Path) -> Result<PathBuf, String> {
    let absolute = std::path::absolute(path).map_err(|e| e.to_string())?;
    let mut prefix = absolute.as_path();
    let mut suffix = Vec::new();
    let mut resolved = loop {
        match fs::canonicalize(prefix) {
            Ok(path) => break path,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let last = prefix
                    .components()
                    .next_back()
                    .ok_or_else(|| e.to_string())?;
                suffix.push(last.as_os_str().to_owned());
                prefix = prefix.parent().ok_or_else(|| e.to_string())?;
            }
            Err(e) => return Err(e.to_string()),
        }
    };
    for part in suffix.iter().rev() {
        match Path::new(part).components().next() {
            Some(Component::ParentDir) => {
                resolved.pop();
            }
            Some(Component::Normal(name)) => resolved.push(name),
            _ => {}
        }
    }
    Ok(resolved)
}
