//! Where a new worktree starts: the default branch of `origin`, another branch of it, or a pull
//! request.
//!
//! A pull request is somebody else's code, so a base is one or the other and never both: a text
//! that names a pull request in any form becomes [`Base::PullRequest`], and every other text is a
//! branch and is fetched as `refs/heads/<name>` only.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::bg::outcome::LaunchError;
use crate::worktree::git::{GitError, error_line, run_failed, safe_text};
use crate::worktree::prepare::{Calls, FIX_AND_RETRY, LOCAL, NETWORK, fresh_base, usable_branch};

/// How the base of a tree with a pull request begins in its record.
const PULL_REQUEST: &str = "pull request #";
/// Longest text of the person that a refusal repeats.
const SHOWN: usize = 80;

/// What `--base` names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Base {
    /// A branch of `origin`.
    Branch(String),
    /// A pull request of the repository that `origin` is.
    PullRequest(u64),
    /// The address of a pull request. Only Git can say whether it is of this repository.
    Address(Address),
}

/// The address of a pull request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    host: String,
    repository: String,
    number: u64,
}

impl Base {
    /// Read what a person typed. The error is one sentence that says what is wrong with it.
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("--base needs the name of a branch or a pull request.".to_owned());
        }
        if text.starts_with('-') || text.chars().any(talaria_core::text::is_neutralized) {
            return Err(format!(
                "--base {} is not the name of a branch.",
                shown(text)
            ));
        }
        if let Some(number) = text.strip_prefix('#').filter(|rest| is_number(rest)) {
            return pull_request(number, text);
        }
        let by_ref = text.strip_prefix("refs/").unwrap_or(text);
        if let Some(rest) = by_ref.strip_prefix("pull/")
            && let Some(number) = rest.strip_suffix("/head").filter(|rest| is_number(rest))
        {
            return pull_request(number, text);
        }
        if text.starts_with("refs/") {
            return Err(format!(
                "--base {} is a ref. Give a branch by its name, or a pull request as '#123'.",
                shown(text)
            ));
        }
        if let Some(address) = address(text) {
            return address.map(Self::Address);
        }
        Ok(Self::Branch(text.to_owned()))
    }
}

/// Whether the record of a tree says that it holds a pull request.
#[must_use]
pub fn is_pull_request(base_ref: &str) -> bool {
    base_ref.starts_with(PULL_REQUEST)
}

/// The base of a tree with pull request `number`, as its record and every line name it.
fn pull_request_name(number: u64) -> String {
    format!("{PULL_REQUEST}{number}")
}

fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

fn pull_request(number: &str, text: &str) -> Result<Base, String> {
    numbered(number, text).map(Base::PullRequest)
}

fn numbered(number: &str, text: &str) -> Result<u64, String> {
    number
        .parse()
        .ok()
        .filter(|number| *number > 0)
        .ok_or_else(|| {
            format!(
                "--base {} is not the number of a pull request.",
                shown(text)
            )
        })
}

/// `text` as an address. `None` when it is not one; an error when it is the address of something
/// else, because the name of a branch never holds `://`.
fn address(text: &str) -> Option<Result<Address, String>> {
    let lower = text.to_ascii_lowercase();
    let rest = match text.split_once("://") {
        Some(_) if lower.starts_with("https://") || lower.starts_with("http://") => {
            &text[text.find("://")? + 3..]
        }
        Some(_) => return Some(Err(no_pull_request(text))),
        // The same address without `https://`, as a browser shows it.
        None => {
            let is_address = text.split('/').next()?.contains('.') && text.contains("/pull/");
            is_address.then_some(text)?
        }
    };
    let rest = rest.split(['?', '#']).next()?;
    let mut parts = rest.split('/');
    let found = (|| {
        let host = parts.next().filter(|host| !host.is_empty())?;
        let owner = parts.next().filter(|owner| !owner.is_empty())?;
        let name = parts.next().filter(|name| !name.is_empty())?;
        let number = (parts.next()? == "pull").then(|| parts.next())??;
        is_number(number).then(|| (host, format!("{owner}/{name}"), number))
    })();
    let Some((host, repository, number)) = found else {
        return Some(Err(no_pull_request(text)));
    };
    Some(numbered(number, text).map(|number| Address {
        host: host_name(host),
        repository,
        number,
    }))
}

fn no_pull_request(text: &str) -> String {
    format!(
        "--base {} is not the address of a pull request.",
        shown(text)
    )
}

/// The person's text in a refusal: quoted, cut, and with nothing in it a terminal acts on.
fn shown(text: &str) -> String {
    let mut cut: String = text.chars().take(SHOWN).collect();
    if cut.len() < text.len() {
        cut.push('…');
    }
    format!("'{}'", talaria_core::text::sanitize(&cut))
}

/// A host for comparing: in small letters, without the names GitHub gives to one host twice.
fn host_name(host: &str) -> String {
    let host = host.to_ascii_lowercase();
    match host.as_str() {
        "www.github.com" | "ssh.github.com" => "github.com".to_owned(),
        _ => host,
    }
}

/// Host and `owner/name` of the repository at a Git address. `None` for a folder.
fn repository_at(url: &str) -> Option<(String, String)> {
    let (authority, path) = match url.split_once("://") {
        Some((scheme, _)) if scheme.eq_ignore_ascii_case("file") => return None,
        Some((_, rest)) => rest.split_once('/')?,
        // `user@host:owner/name`. A slash before the colon makes it a folder.
        None => url
            .split_once(':')
            .filter(|(host, _)| !host.contains('/'))?,
    };
    let host = authority.rsplit('@').next()?;
    let host = host.split(':').next().filter(|host| !host.is_empty())?;
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    Some((host_name(host), path.to_owned()))
}

/// The commit a new tree starts at, and how its record names where that is from.
pub(super) struct Start {
    pub(super) base_ref: String,
    pub(super) commit: String,
    pub(super) is_fetched: bool,
    pub(super) warnings: Vec<String>,
}

/// Fetch `base` from `origin` and say which commit it is at. Nothing is made in the repository
/// beyond what a fetch writes.
pub(super) async fn start_at(
    calls: &Calls<'_>,
    main_root: &Path,
    base: &Base,
) -> Result<Start, LaunchError> {
    let number = match base {
        Base::Branch(name) => return start_at_branch(calls, main_root, name).await,
        Base::PullRequest(number) => *number,
        Base::Address(address) => {
            require_same_repository(calls, main_root, address).await?;
            address.number
        }
    };
    Ok(Start {
        base_ref: pull_request_name(number),
        commit: fetch_pull_request(calls, main_root, number).await?,
        is_fetched: true,
        warnings: Vec::new(),
    })
}

async fn start_at_branch(
    calls: &Calls<'_>,
    main_root: &Path,
    name: &str,
) -> Result<Start, LaunchError> {
    if !usable_branch(calls, main_root, name).await? {
        return Err(LaunchError {
            what: format!(
                "Git does not accept {} as the name of a branch.",
                shown(name)
            ),
            next_step: "Give --base the name of a branch of origin; nothing was started."
                .to_owned(),
        });
    }
    let (commit, is_fetched, warnings) = match fresh_base(calls, main_root, name).await {
        Ok((commit, true, warnings)) => (commit, true, warnings),
        fallen_back => {
            // The fetch failed. An answer from origin that it has no such branch counts more than
            // the copy from an earlier fetch.
            refuse_missing(calls, main_root, name).await?;
            fallen_back?
        }
    };
    Ok(Start {
        base_ref: format!("origin/{name}"),
        commit,
        is_fetched,
        warnings,
    })
}

/// Fail when `origin` answers that it does not have the branch. An `origin` that does not answer
/// is no such answer.
async fn refuse_missing(
    calls: &Calls<'_>,
    main_root: &Path,
    name: &str,
) -> Result<(), LaunchError> {
    let reference = format!("refs/heads/{name}");
    let listed = match calls
        .read(main_root, &["ls-remote", "origin", &reference], NETWORK)
        .await
    {
        Ok(listed) => listed,
        Err(GitError::TimedOut | GitError::Io(_)) => return Ok(()),
        Err(error) => return Err(run_failed(error, "ask origin for the branch")),
    };
    let has_it = |line: &str| line.split_once('\t').is_some_and(|(_, at)| at == reference);
    if listed.status != 0 || listed.stdout.lines().any(has_it) {
        return Ok(());
    }
    let copy = format!("refs/remotes/origin/{name}");
    let copied = calls
        .read(
            main_root,
            &["show-ref", "--verify", "--quiet", &copy],
            LOCAL,
        )
        .await
        .is_ok_and(|output| output.status == 0);
    let shown = safe_text(name);
    let next_step = if copied {
        format!(
            "This repository still has a copy from earlier, origin/{shown}; git worktree add can \
             start from it by hand. Nothing was started."
        )
    } else if let Some(rest) = name.strip_prefix("origin/") {
        format!(
            "Give the name without origin/, as in --base {}; nothing was started.",
            safe_text(rest)
        )
    } else {
        "Check the name with git ls-remote --heads origin; nothing was started.".to_owned()
    };
    Err(LaunchError {
        what: format!("origin has no branch named {shown}."),
        next_step,
    })
}

/// Refuse an address of another repository than the one `origin` is.
async fn require_same_repository(
    calls: &Calls<'_>,
    main_root: &Path,
    address: &Address,
) -> Result<(), LaunchError> {
    // `insteadOf` can put another address in the place of the one in the settings. The person knows
    // the repository by either.
    for arguments in [
        ["config", "--get-all", "remote.origin.url"],
        ["remote", "get-url", "origin"],
    ] {
        let found = calls
            .read(main_root, &arguments, LOCAL)
            .await
            .map_err(|error| run_failed(error, "look up the origin remote"))?;
        let first = found.stdout.lines().next().unwrap_or_default();
        if repository_at(first.trim()).is_some_and(|(host, repository)| {
            host == address.host && repository.eq_ignore_ascii_case(&address.repository)
        }) {
            return Ok(());
        }
    }
    // The address of origin is not repeated: it can hold a password.
    Err(LaunchError {
        what: format!(
            "that pull request is in {}, which is not the repository origin points to.",
            safe_text(&address.repository)
        ),
        next_step: "Run it in a checkout of that repository; nothing was started.".to_owned(),
    })
}

/// The newest commit of a pull request. It is fetched under a name of its own that is gone again
/// afterwards, so no branch and no upstream points at it.
async fn fetch_pull_request(
    calls: &Calls<'_>,
    main_root: &Path,
    number: u64,
) -> Result<String, LaunchError> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let place = format!(
        "refs/talaria/fetched/{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let refspec = format!("+refs/pull/{number}/head:{place}");
    let arguments = [
        "fetch",
        "--no-tags",
        "--no-recurse-submodules",
        "--quiet",
        "origin",
        &refspec,
    ];
    let fetched = calls.write(main_root, &arguments, NETWORK).await;
    let commit = format!("{place}^{{commit}}");
    let read = calls
        .read(
            main_root,
            &["rev-parse", "--verify", "--quiet", &commit],
            LOCAL,
        )
        .await;
    // Also after a stop: a fetch that was ended late can have made it.
    let _ = calls
        .git
        .run(main_root, &["update-ref", "-d", &place], LOCAL)
        .await;
    let reason = match fetched {
        Ok(output) if output.status == 0 => {
            let read = read.map_err(|error| run_failed(error, "read the pull request"))?;
            let commit = read.stdout.trim();
            if read.status == 0 && !commit.is_empty() {
                return Ok(commit.to_owned());
            }
            "git could not read it after fetching it".to_owned()
        }
        Ok(output) => error_line(&output),
        Err(GitError::TimedOut) => "timed out after 30 seconds".to_owned(),
        Err(GitError::Io(reason)) => safe_text(&reason),
        Err(error) => return Err(run_failed(error, "fetch the pull request")),
    };
    Err(LaunchError {
        what: format!("could not fetch pull request #{number} from origin ({reason})."),
        next_step: format!("Check the number and your access to origin. {FIX_AND_RETRY}"),
    })
}

/// What is said about a tree with somebody else's code.
pub(super) fn foreign_code(base_ref: &str) -> String {
    format!(
        "This worktree holds somebody else's code, from {base_ref}, and its instruction files \
         steer the agent. What .worktreeinclude lists was not brought into it."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(text: &str) -> Base {
        Base::parse(text).unwrap_or_else(|error| panic!("{text}: {error}"))
    }

    #[test]
    fn a_pull_request_is_one_by_every_name_it_has() {
        for text in ["#7", " #7 ", "#007", "refs/pull/7/head", "pull/7/head"] {
            assert_eq!(parsed(text), Base::PullRequest(7), "{text}");
        }
        for text in [
            "https://github.com/Acme/App/pull/7",
            "HTTPS://GitHub.com/Acme/App/pull/7/files?w=1#diff",
            "http://www.github.com/Acme/App/pull/7/",
            "github.com/Acme/App/pull/7",
        ] {
            let Base::Address(address) = parsed(text) else {
                panic!("{text}");
            };
            assert_eq!(address.host, "github.com");
            assert_eq!(address.repository, "Acme/App");
            assert_eq!(address.number, 7);
        }
    }

    #[test]
    fn everything_else_is_a_branch() {
        for text in [
            "release-2",
            "feature/pull/7",
            "7",
            "#",
            "#a",
            "v1.2/x",
            "pull/7",
        ] {
            assert_eq!(parsed(text), Base::Branch(text.to_owned()));
        }
    }

    #[test]
    fn other_refs_other_addresses_and_unsafe_names_are_refused() {
        for text in [
            "",
            "  ",
            "-x",
            "--upload-pack=x",
            "a\u{1b}[31m",
            "a\nb",
            "x\u{202e}y",
            "#0",
            "#99999999999999999999999",
            "refs/heads/main",
            "refs/pull/7/merge",
            "refs/pull/x/head",
            "refs/remotes/origin/main",
            "https://github.com/acme/app",
            "https://github.com/acme/app/issues/7",
            "https://github.com/acme/app/pull/x",
            "https://github.com/acme/app/pull/0",
            "ssh://git@github.com/acme/app/pull/7",
            "ext::sh -c x://y",
        ] {
            let error = Base::parse(text).unwrap_err();
            assert!(error.ends_with('.'), "{error}");
            assert!(
                !error.chars().any(talaria_core::text::is_neutralized),
                "{error:?}"
            );
        }
    }

    #[test]
    fn a_repository_is_the_same_in_every_form_of_its_address() {
        for url in [
            "https://github.com/acme/app",
            "https://github.com/acme/app.git",
            "https://user:word@github.com/acme/app.git/",
            "ssh://git@github.com/acme/app.git",
            "ssh://git@ssh.github.com:443/acme/app.git",
            "git@github.com:acme/app.git",
            "github.com:acme/app",
        ] {
            assert_eq!(
                repository_at(url),
                Some(("github.com".to_owned(), "acme/app".to_owned())),
                "{url}"
            );
        }
        for url in [
            "/srv/app.git",
            "../app.git",
            "file:///srv/app.git",
            "",
            "./a:b/c",
        ] {
            assert_eq!(repository_at(url), None, "{url}");
        }
    }

    #[test]
    fn a_record_says_whether_it_is_a_pull_request() {
        assert!(is_pull_request(&pull_request_name(7)));
        assert!(!is_pull_request("origin/pull request #7"));
        assert!(!is_pull_request("origin/main"));
    }
}
