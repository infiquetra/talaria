//! Saved model file persistence scenarios. Issue 230.

use crate::mock_gateway::MockGateway;

use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use talaria_app::models::ModelService;
use talaria_app::models_file::SavedModelsFile;
use talaria_core::models::{
    Effort, ModelsEffect, ModelsInput, ModelsState, PickerKey, SavedChange, SavedModels,
};
use talaria_core::mutation::MutationOutcome;

/// A saved-models file in a folder of its own. A name made from the clock is not unique: two
/// tests that start in the same tick of it share one file and read each other's choices.
struct TempModels {
    path: PathBuf,
    _folder: tempfile::TempDir,
}

impl TempModels {
    fn new() -> Self {
        let folder = tempfile::tempdir().expect("temporary folder");
        Self {
            path: folder.path().join("models.json"),
            _folder: folder,
        }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

fn assert_unreadable(error: &str) {
    let prefix = "~/.talaria/models.json could not be read (";
    let suffix = "); favourites and saved defaults are off until it is fixed or removed.";
    assert!(error.starts_with(prefix), "{error}");
    assert!(error.ends_with(suffix), "{error}");
    let reason = &error[prefix.len()..error.len() - suffix.len()];
    assert!(!reason.is_empty(), "{error}");
}

#[test]
fn file_round_trip_and_errors() {
    let file = TempModels::new();
    let body = json!({
        "version": 1,
        "favourites": ["ollama-cloud::glm-5"],
        "defaults": {
            "fixture": {"model": "glm-5", "provider": "ollama-cloud", "effort": "high"}
        }
    });
    fs::write(file.path(), body.to_string()).expect("write sample");
    let loaded = SavedModels::read(file.path()).expect("read sample");
    assert_eq!(loaded.favourites, vec!["ollama-cloud::glm-5".to_owned()]);
    let saved = loaded.defaults.get("fixture").expect("fixture default");
    assert_eq!(saved.model.as_deref(), Some("glm-5"));
    assert_eq!(saved.provider.as_deref(), Some("ollama-cloud"));
    assert_eq!(saved.effort, Some(Effort::High));
    loaded.write(file.path()).expect("write back");
    let again = SavedModels::read(file.path()).expect("read back");
    assert_eq!(again, loaded);

    let mut extra = body.clone();
    extra["note"] = json!("keep me out");
    fs::write(file.path(), extra.to_string()).expect("write extra");
    let loaded = SavedModels::read(file.path()).expect("unknown key is ignored");
    loaded.write(file.path()).expect("rewrite");
    let text = fs::read_to_string(file.path()).expect("reread");
    assert!(!text.contains("note"));

    fs::remove_file(file.path()).expect("remove");
    let missing = SavedModels::read(file.path()).expect("missing file is empty");
    assert_eq!(missing, SavedModels::empty());

    let bad = [
        "{",
        r#"{"version":2,"favourites":[],"defaults":{}}"#,
        r#"{"version":1,"favourites":"nope","defaults":{}}"#,
        r#"{"version":1,"favourites":[],"defaults":{"fixture":{"effort":"hgih"}}}"#,
    ];
    for body in bad {
        fs::write(file.path(), body).expect("write bad file");
        let before = fs::read(file.path()).expect("read bytes");
        let error = SavedModels::read(file.path()).expect_err("bad file");
        assert_unreadable(&error);
        let after = fs::read(file.path()).expect("bytes after the refused read");
        assert_eq!(before, after);
    }
}

fn favourite(route: &str) -> SavedChange {
    SavedChange::Favourite {
        route: route.into(),
        starred: true,
    }
}

fn recent(profile: &str, provider: &str, model: &str) -> SavedChange {
    SavedChange::Recent {
        profile: profile.into(),
        provider: provider.into(),
        model: model.into(),
    }
}

/// What a second Talaria saves after the first one has read the file.
fn second_client_saves(path: &Path) {
    SavedModels::update(
        path,
        &[
            favourite("two::gamma"),
            SavedChange::Default {
                profile: "fixture".into(),
                route: Some(("gamma".into(), "two".into())),
                effort: Some(Some(Effort::Low)),
            },
            recent("fixture", "two", "gamma"),
        ],
    )
    .expect("the second client saves");
}

#[test]
fn an_update_keeps_what_another_client_saved_since_this_one_read_the_file() {
    let file = TempModels::new();
    fs::write(
        file.path(),
        json!({"version": 1, "favourites": ["one::alpha"], "defaults": {}}).to_string(),
    )
    .expect("write sample");
    let first = SavedModels::read(file.path()).expect("the first client reads");
    second_client_saves(file.path());

    let written = SavedModels::update(file.path(), &[recent("fixture", "one", "beta")])
        .expect("the first client saves a switch");
    let on_disk = SavedModels::read(file.path()).expect("read back");
    assert_eq!(written, on_disk);
    assert_eq!(on_disk.favourites, ["one::alpha", "two::gamma"]);
    let default = &on_disk.defaults["fixture"];
    assert_eq!(default.model.as_deref(), Some("gamma"));
    assert_eq!(default.provider.as_deref(), Some("two"));
    assert_eq!(default.effort, Some(Effort::Low));
    assert_eq!(on_disk.recent("fixture"), ["one::beta", "two::gamma"]);
    assert_ne!(first, on_disk, "the first client's copy was older");

    // A change the file already holds rewrites nothing.
    let before = fs::metadata(file.path()).expect("metadata").modified().ok();
    SavedModels::update(file.path(), &[favourite("two::gamma")]).expect("no change");
    let after = fs::metadata(file.path()).expect("metadata").modified().ok();
    assert_eq!(before, after);

    // A corrupt file is refused and left as it is.
    fs::write(file.path(), "{").expect("corrupt");
    let error = SavedModels::update(file.path(), &[favourite("one::beta")]).expect_err("refused");
    assert_unreadable(&error);
    assert_eq!(fs::read_to_string(file.path()).expect("bytes"), "{");
}

#[test]
fn writers_at_the_same_moment_all_keep_their_changes() {
    let file = TempModels::new();
    let routes: Vec<String> = (0..12).map(|i| format!("p::model-{i:02}")).collect();
    std::thread::scope(|scope| {
        for route in &routes {
            let path = file.path();
            scope.spawn(move || {
                SavedModels::update(path, &[favourite(route)]).expect("a writer saves");
            });
        }
    });
    let mut kept = SavedModels::read(file.path())
        .expect("read back")
        .favourites;
    kept.sort();
    assert_eq!(kept, routes, "the lock lets no writer overwrite another");
}

/// Hold the lock another Talaria would hold, and save something every so often while doing so,
/// as a queue of writers on a slow disk does.
fn hold_the_lock(path: &Path, saves: u32) -> std::thread::JoinHandle<()> {
    let name = path.file_name().expect("file name").to_string_lossy();
    let lock = fs::File::create(path.with_file_name(format!(".{name}.lock"))).expect("lock file");
    lock.lock().expect("the lock is free");
    let path = path.to_path_buf();
    std::thread::spawn(move || {
        for save in 0..saves {
            std::thread::sleep(std::time::Duration::from_millis(500));
            let body = json!({"version": 1, "favourites": [format!("p::{save}")], "defaults": {}});
            let next = path.with_extension("next");
            fs::write(&next, body.to_string()).expect("write");
            fs::rename(next, &path).expect("replace");
        }
        if saves == 0 {
            std::thread::sleep(std::time::Duration::from_secs(4));
        }
        drop(lock);
    })
}

#[test]
fn a_writer_waits_while_others_are_still_saving() {
    let file = TempModels::new();
    let others = hold_the_lock(file.path(), 6);
    let saved = SavedModels::update(file.path(), &[favourite("one::beta")]);
    others.join().expect("the other writers");
    assert_eq!(saved.expect("saved").favourites, ["p::5", "one::beta"]);
}

#[test]
fn a_writer_gives_up_on_a_lock_nobody_is_using() {
    let file = TempModels::new();
    let stuck = hold_the_lock(file.path(), 0);
    let error = SavedModels::update(file.path(), &[favourite("one::beta")]).expect_err("stuck");
    assert_unreadable(&error);
    assert!(!file.path().exists());
    stuck.join().expect("the stuck writer");
}

fn two_providers() -> serde_json::Value {
    json!({
        "model": "alpha",
        "provider": "one",
        "providers": [
            {"slug": "one", "name": "One", "models": ["alpha", "beta"],
             "is_current": true, "authenticated": true},
            {"slug": "two", "name": "Two", "models": ["gamma"], "authenticated": true}
        ]
    })
}

/// Switch to `one / beta` for this session only, the way the picker does, and return the
/// write the picker asks for.
fn session_only_switch(state: &mut ModelsState) -> ModelsEffect {
    const SID: &str = "sess-model-1";
    for input in [
        ModelsInput::SessionOpened {
            session_id: SID.into(),
            revision: Some(12),
            execution_generation: Some(4),
        },
        ModelsInput::ForegroundChanged {
            session_id: Some(SID.into()),
        },
        ModelsInput::OpenPicker {
            session_id: Some(SID.into()),
            profile: "fixture".into(),
        },
        ModelsInput::OptionsLoaded {
            metadata: Default::default(),
            session_id: SID.into(),
            result: serde_json::from_value(two_providers()).expect("catalogue"),
        },
        ModelsInput::EffortRead {
            session_id: SID.into(),
            value: Some("high".into()),
        },
        ModelsInput::Picker(PickerKey::Down),
    ] {
        let _ = state.update(input);
    }
    let request = state
        .update(ModelsInput::Picker(PickerKey::Enter))
        .into_iter()
        .find_map(|effect| match effect {
            ModelsEffect::Mutate(request) => Some(request),
            _ => None,
        })
        .expect("a switch request");
    assert_eq!(request.payload["model"], "beta");
    state
        .update(ModelsInput::MutationReturned {
            request,
            outcome: MutationOutcome::Committed(json!({
                "session_id": SID, "operation": "model", "model": "beta", "provider": "one"
            })),
        })
        .into_iter()
        .find(|effect| matches!(effect, ModelsEffect::SaveFile(..)))
        .expect("the switch is saved as recent")
}

#[tokio::test]
async fn a_session_only_switch_keeps_another_clients_newer_choices() {
    let (_gateway, client, _stream) = MockGateway::start().await;
    let directory = tempfile::tempdir().expect("model state directory");
    let path = directory.path().join("models.json");
    fs::write(
        &path,
        json!({"version": 1, "favourites": ["one::alpha"], "defaults": {}}).to_string(),
    )
    .expect("write sample");

    // Both clients read the same file; the second saves a favourite, a default and a switch.
    let mut first = ModelsState::new("first", SavedModels::read(&path));
    second_client_saves(&path);
    let write = session_only_switch(&mut first);
    let ModelsEffect::SaveFile(copy, _) = &write else {
        panic!("a file write");
    };
    assert_eq!(
        copy.favourites,
        ["one::alpha"],
        "the first client's own copy never saw the second client's choices"
    );

    let service = ModelService::new(client, &path, directory.path(), false, "fixture");
    assert_eq!(service.execute(write).await, [ModelsInput::FileSaved]);
    let on_disk = SavedModels::read(&path).expect("read back");
    assert_eq!(on_disk.favourites, ["one::alpha", "two::gamma"]);
    assert_eq!(on_disk.defaults["fixture"].model.as_deref(), Some("gamma"));
    assert_eq!(on_disk.defaults["fixture"].effort, Some(Effort::Low));
    assert_eq!(on_disk.recent("fixture"), ["one::beta", "two::gamma"]);
}

#[tokio::test]
async fn a_change_a_failed_write_left_behind_goes_out_with_the_next_write() {
    let (_gateway, client, _stream) = MockGateway::start().await;
    let directory = tempfile::tempdir().expect("model state directory");
    let path = directory.path().join("models.json");
    let service = ModelService::new(client, &path, directory.path(), false, "fixture");
    let write = |change: SavedChange| ModelsEffect::SaveFile(SavedModels::empty(), vec![change]);

    fs::write(&path, "{").expect("corrupt");
    let failed = service.execute(write(favourite("one::alpha"))).await;
    assert!(matches!(&failed[..], [ModelsInput::FileFailed { .. }]));
    assert_eq!(fs::read_to_string(&path).expect("bytes"), "{");

    fs::remove_file(&path).expect("the owner removes the corrupt file");
    let saved = service.execute(write(favourite("one::beta"))).await;
    assert_eq!(saved, [ModelsInput::FileSaved]);
    let on_disk = SavedModels::read(&path).expect("read back");
    assert_eq!(on_disk.favourites, ["one::alpha", "one::beta"]);

    // Nothing is replayed twice.
    let again = service.execute(write(SavedChange::Favourite {
        route: "one::alpha".into(),
        starred: false,
    }));
    assert_eq!(again.await, [ModelsInput::FileSaved]);
    let _ = service.execute(write(favourite("two::gamma"))).await;
    assert_eq!(
        SavedModels::read(&path).expect("read back").favourites,
        ["one::beta", "two::gamma"]
    );
}
