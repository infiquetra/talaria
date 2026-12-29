//! Whether the commands of a session run where its worktree is. Hermes can run them on another
//! machine or in a container, and then the tree on this disk stays as it was made.

use std::path::Path;
use std::time::Duration;

use crate::local_hermes::LocalHermes;
use crate::worktree::git::safe_text;

/// How long the setting of a container may take to read. The session waits for the answer.
const SETTING: Duration = Duration::from_secs(5);
/// The setting that brings the folder of a session into its container.
const MOUNT: &str = "terminal.docker_mount_cwd_to_workspace";

/// The warning for a session in a new tree, from where Hermes says its commands run. `None` when
/// they run in the tree, and for a gateway that does not say. `home` is the Hermes home of the
/// gateway; without one the setting of a container stays unknown.
pub(crate) async fn warning(
    backend: Option<&str>,
    home: Option<&Path>,
    profile: &str,
) -> Option<String> {
    let backend = backend?;
    let has_folder = match (backend, home) {
        ("docker", Some(home)) => {
            tokio::time::timeout(SETTING, container_has_folder(home, profile))
                .await
                .unwrap_or(None)
        }
        _ => None,
    };
    text(backend, has_folder)
}

async fn container_has_folder(home: &Path, profile: &str) -> Option<bool> {
    let local = LocalHermes::of_this_computer(home.to_owned());
    let service = crate::settings::discover_service(&local).await?;
    let settings = service.effective_config(profile).await.ok()?;
    let value = settings.pointer("/terminal/docker_mount_cwd_to_workspace")?;
    // Hermes takes these words for yes too.
    Some(value.as_bool().unwrap_or_else(|| {
        value.as_str().is_some_and(|word| {
            ["1", "true", "yes", "on"].contains(&word.trim().to_lowercase().as_str())
        })
    }))
}

fn text(backend: &str, has_folder: Option<bool>) -> Option<String> {
    let place = match backend {
        "local" | "" => return None,
        "docker" if has_folder == Some(true) => return None,
        "docker" => "in a Docker container".to_owned(),
        "ssh" => "on another machine, over ssh".to_owned(),
        other => format!("in the sandbox {}", safe_text(other)),
    };
    Some(match (backend, has_folder) {
        ("docker", None) => format!(
            "The commands of this session run {place} and may not reach this worktree. They reach \
             it when the Hermes setting {MOUNT} is on."
        ),
        ("docker", _) => format!(
            "The commands of this session run {place} and do not reach this worktree. Turn on the \
             Hermes setting {MOUNT} and start a new session to bring it in."
        ),
        _ => format!("The commands of this session run {place} and do not reach this worktree."),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_that_run_in_the_tree_need_no_warning() {
        assert_eq!(text("local", None), None);
        assert_eq!(text("", None), None);
        assert_eq!(text("docker", Some(true)), None);
    }

    #[test]
    fn a_warning_names_the_place_and_says_may_only_when_it_is_unknown() {
        let ssh = text("ssh", None).unwrap();
        assert!(ssh.contains("over ssh and do not reach"), "{ssh}");
        let cloud = text("vercel_sandbox", None).unwrap();
        assert!(cloud.contains("sandbox vercel_sandbox"), "{cloud}");
        let off = text("docker", Some(false)).unwrap();
        assert!(off.contains(MOUNT) && off.contains("do not reach"), "{off}");
        let unknown = text("docker", None).unwrap();
        assert!(
            unknown.contains(MOUNT) && unknown.contains("may not reach"),
            "{unknown}"
        );
        assert!(!text("a\u{1b}[31m", None).unwrap().contains('\u{1b}'));
    }

    #[tokio::test]
    async fn a_gateway_that_says_nothing_gets_no_warning() {
        assert_eq!(warning(None, None, "default").await, None);
        assert!(
            warning(Some("docker"), None, "default")
                .await
                .unwrap()
                .contains("may not reach")
        );
    }
}
