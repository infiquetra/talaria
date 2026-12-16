use std::{fs, path::Path};
use talaria_workflow::builtins::{
    BUILTINS, InstallAction, InstallMode, ScriptArg, install, resolve_script_arg,
};
fn setup() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}
#[test]
fn hyper_installs_beside_a_legacy_workflow_and_is_the_only_listed_name() {
    use talaria_workflow::builtins::{get, names};
    assert_eq!(get("hivecode").unwrap().name, "hyper");
    assert!(!names().contains("hivecode"));
    let temp = setup();
    let dir = temp.path();
    let old = dir.join("hivecode.js");
    fs::write(&old, "my original script").unwrap();
    assert_eq!(
        resolve_script_arg("hivecode", dir).unwrap(),
        ScriptArg::MissingBuiltin {
            name: "hyper".into(),
            path: dir.join("hyper.js")
        }
    );
    install(dir, InstallMode::MissingOnly).unwrap();
    assert_eq!(fs::read_to_string(&old).unwrap(), "my original script");
    assert_eq!(
        fs::read_to_string(dir.join("hyper.js")).unwrap(),
        get("hyper").unwrap().source
    );
    for name in ["hivecode", "hyper"] {
        assert_eq!(
            resolve_script_arg(name, dir).unwrap(),
            ScriptArg::Named {
                name: "hyper".into(),
                path: dir.join("hyper.js"),
                builtin: true,
            }
        );
    }
    assert_eq!(
        resolve_script_arg(old.to_str().unwrap(), dir).unwrap(),
        ScriptArg::Path(old)
    );
    let (listed, _) = talaria_workflow::roster_cli::list_workflows(dir);
    assert_eq!(
        listed.iter().filter(|entry| entry.name == "hyper").count(),
        1
    );
    assert!(!listed.iter().any(|entry| entry.name == "hivecode"));
}

#[test]
fn creates_then_reports_unchanged() {
    let t = setup();
    let d = t.path().join("workflows");
    let first = install(&d, InstallMode::MissingOnly).unwrap();
    assert_eq!(first.len(), 5);
    assert_eq!(first.len(), BUILTINS.len());
    assert!(first.iter().all(|x| x.action == InstallAction::Created));
    for b in BUILTINS {
        assert_eq!(
            fs::read_to_string(d.join(format!("{}.js", b.name))).unwrap(),
            b.source
        );
    }
    assert!(
        install(&d, InstallMode::MissingOnly)
            .unwrap()
            .iter()
            .all(|x| x.action == InstallAction::Unchanged)
    );
}
#[test]
fn keeps_a_modified_file_without_force() {
    let t = setup();
    install(t.path(), InstallMode::MissingOnly).unwrap();
    let f = t.path().join("review-branch.js");
    fs::write(&f, "edited").unwrap();
    let out = install(t.path(), InstallMode::MissingOnly).unwrap();
    assert_eq!(
        out.iter()
            .find(|x| x.name == "review-branch")
            .unwrap()
            .action,
        InstallAction::KeptModified
    );
    assert_eq!(fs::read_to_string(f).unwrap(), "edited");
}
#[test]
fn force_writes_a_backup() {
    let t = setup();
    install(t.path(), InstallMode::MissingOnly).unwrap();
    let f = t.path().join("review-branch.js");
    fs::write(&f, "edited").unwrap();
    let out = install(t.path(), InstallMode::Overwrite).unwrap();
    let report = out.iter().find(|x| x.name == "review-branch").unwrap();
    assert_eq!(report.action, InstallAction::Overwritten);
    assert_eq!(
        fs::read_to_string(report.backup.as_ref().unwrap()).unwrap(),
        "edited"
    );
    assert_eq!(
        fs::read_to_string(f).unwrap(),
        BUILTINS
            .iter()
            .find(|b| b.name == "review-branch")
            .unwrap()
            .source
    );
}
#[cfg(unix)]
#[test]
fn creates_the_folder_private() {
    use std::os::unix::fs::PermissionsExt;
    let t = setup();
    let d = t.path().join("out");
    install(&d, InstallMode::MissingOnly).unwrap();
    assert_eq!(
        fs::metadata(&d).unwrap().permissions().mode() & 0o777,
        0o700
    );
    for b in BUILTINS {
        assert_eq!(
            fs::metadata(d.join(format!("{}.js", b.name)))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
}
#[cfg(unix)]
#[test]
fn never_writes_through_a_symlink() {
    use std::os::unix::fs::symlink;
    let t = setup();
    let d = t.path().join("out");
    fs::create_dir(&d).unwrap();
    let sentinel = t.path().join("sentinel");
    fs::write(&sentinel, "untouched").unwrap();
    let target = d.join("review-branch.js");
    symlink(&sentinel, &target).unwrap();
    for mode in [InstallMode::MissingOnly, InstallMode::Overwrite] {
        let report = install(&d, mode).unwrap();
        assert_eq!(
            report
                .iter()
                .find(|x| x.name == "review-branch")
                .unwrap()
                .action,
            InstallAction::KeptModified
        );
        assert_eq!(fs::read_to_string(&sentinel).unwrap(), "untouched");
    }
    fs::remove_file(&target).unwrap();
    fs::write(&target, "edited").unwrap();
    let backup = d.join("review-branch.js.bak");
    symlink(&sentinel, &backup).unwrap();
    install(&d, InstallMode::Overwrite).unwrap();
    assert_eq!(fs::read_to_string(&sentinel).unwrap(), "untouched");
    assert!(
        !fs::symlink_metadata(backup)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    let other = t.path().join("other");
    fs::create_dir(&other).unwrap();
    let planted = other.join(format!(".review-branch.js.tmp-{}-0", std::process::id()));
    symlink(&sentinel, &planted).unwrap();
    install(&other, InstallMode::MissingOnly).unwrap();
    assert_eq!(fs::read_to_string(&sentinel).unwrap(), "untouched");
    assert!(
        fs::symlink_metadata(&planted)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    let actual = t.path().join("actual");
    fs::create_dir(&actual).unwrap();
    let linked = t.path().join("linked");
    symlink(&actual, &linked).unwrap();
    install(&linked, InstallMode::MissingOnly).unwrap();
    assert!(actual.join("review-branch.js").is_file());
}
#[test]
fn error_names_the_path() {
    let t = setup();
    let path = t.path().join("not-a-folder");
    fs::write(&path, "file").unwrap();
    let err = install(&path, InstallMode::MissingOnly).unwrap_err();
    assert!(err.to_string().contains(path.to_str().unwrap()));
}
#[test]
fn leaves_other_files_alone() {
    let t = setup();
    let f = t.path().join("unrelated");
    fs::write(&f, "keep").unwrap();
    install(t.path(), InstallMode::Overwrite).unwrap();
    assert_eq!(fs::read_to_string(f).unwrap(), "keep");
}
#[test]
fn resolve_script_arg_rules() {
    let t = setup();
    let d = t.path();
    let arg = resolve_script_arg("review-branch", d).unwrap();
    assert!(
        matches!(arg,ScriptArg::MissingBuiltin { name, path } if name=="review-branch" && path==d.join("review-branch.js"))
    );
    assert!(!d.join("review-branch.js").exists());
    assert!(
        matches!(resolve_script_arg("custom.js",d).unwrap(),ScriptArg::Path(p) if p==Path::new("custom.js"))
    );
    assert_eq!(
        resolve_script_arg("no-such-builtin", d).unwrap_err(),
        format!(
            "no workflow named 'no-such-builtin' in {}; built-ins: fix-failing-tests, research, review-branch, hyper, attempts",
            d.display()
        )
    );
    assert!(
        matches!(resolve_script_arg("attempts", d).unwrap(), ScriptArg::MissingBuiltin { name, path } if name == "attempts" && path == d.join("attempts.js"))
    );
}

#[cfg(unix)]
#[test]
fn one_unreadable_builtin_is_kept_with_its_reason_and_the_rest_still_install() {
    use std::os::unix::fs::PermissionsExt;
    let t = setup();
    let d = t.path().join("workflows");
    fs::create_dir(&d).unwrap();
    // The second built-in in the list exists but cannot be read.
    let blocked = &BUILTINS[1];
    let path = d.join(format!("{}.js", blocked.name));
    fs::write(&path, "kept as it is").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read(&path).is_ok() {
        return; // running with rights that ignore permissions
    }
    for mode in [InstallMode::MissingOnly, InstallMode::Overwrite] {
        let reports = install(&d, mode).unwrap();
        assert_eq!(reports.len(), BUILTINS.len());
        for (builtin, report) in BUILTINS.iter().zip(&reports) {
            assert_eq!(report.name, builtin.name);
            if builtin.name == blocked.name {
                assert_eq!(report.action, InstallAction::KeptModified);
                assert!(
                    report
                        .reason
                        .as_deref()
                        .is_some_and(|r| r.starts_with("could not be read: ")),
                    "{:?}",
                    report.reason
                );
            } else {
                assert!(report.reason.is_none());
                assert!(
                    matches!(
                        report.action,
                        InstallAction::Created | InstallAction::Unchanged
                    ),
                    "{}: {:?}",
                    builtin.name,
                    report.action
                );
                assert!(d.join(format!("{}.js", builtin.name)).is_file());
            }
        }
    }
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "kept as it is");
}
