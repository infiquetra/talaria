//! Installation affects the whole process. Keep this target to one test.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use flight_recorder::FlightMode;
use talaria_app::config::{load_user_config, user_config_path};
use talaria_cli::doctor_cmd::{self, DoctorTarget, doctor_target};
use talaria_cli::{flight, run, startup_config};

#[test]
fn recorder_doctor_screen_and_backup_keep_the_first_read() {
    // The screen reader takes HOME from the environment. Isolate it even if it rereads disk.
    if std::env::var_os("TALARIA_SNAPSHOT_CHILD").is_none() {
        let home = tempfile::tempdir().unwrap();
        let status = Command::new(std::env::current_exe().unwrap())
            .env("HOME", home.path())
            .env_remove("HERMES_HOME")
            .env("TALARIA_SNAPSHOT_CHILD", "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }

    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    let path = user_config_path(&home);
    fs::create_dir(path.parent().unwrap()).unwrap();
    let first = "# preserve comments and spacing\n[flight]\nmode='metadata'\n[history]\nsave=false\n\
                 [hermes]\nhome='~/first'\ndefault_remote='first-remote'\n";
    fs::write(&path, first).unwrap();
    startup_config::load_and_install(Some(&home));
    let initial = startup_config::installed().unwrap();
    assert!(initial.notices.is_empty());
    assert_eq!(initial.config.flight.mode, FlightMode::Metadata);
    assert!(!initial.config.history.save);

    fs::write(
        &path,
        "[flight]\nmode='full'\n[history]\nsave=true\n[hermes]\nhome='~/second'\n",
    )
    .unwrap();
    let disk = load_user_config(&home).config;
    let mut args = doctor_cmd::parse(&["doctor".into()]).unwrap();
    assert_eq!(disk.flight.mode, FlightMode::Full);
    assert!(disk.history.save);
    assert_eq!(disk.hermes.home, Some(home.join("second")));
    assert!(matches!(
        doctor_target(&args, None, &disk.hermes),
        DoctorTarget::Local
    ));

    startup_config::load_and_install(Some(&home));
    assert_eq!(startup_config::installed(), Some(initial));
    let hermes = startup_config::hermes(Some(&home));
    let recorder = flight::load_flight_settings(Some(&home));
    let screen = run::user_config();
    assert_eq!(hermes.home, Some(home.join("first")));
    assert!(matches!(doctor_target(&args, None, &hermes),
        DoctorTarget::Remote(name) if name == "first-remote"));
    assert_eq!(recorder.mode, FlightMode::Metadata);
    assert_eq!(screen.config.flight, recorder);
    assert!(!screen.config.history.save);
    assert_eq!(screen.config.hermes, hermes);
    assert_eq!(&startup_config::get_or_load(Some(&home)), initial);
    assert!(startup_config::remember_last_good(&home).unwrap());
    assert_eq!(
        fs::read(path.with_extension("toml.last-good")).unwrap(),
        first.as_bytes()
    );

    assert!(matches!(doctor_target(&args, Some("  "), &hermes),
        DoctorTarget::Remote(name) if name == "first-remote"));
    assert!(matches!(
        doctor_target(&args, Some("other"), &hermes),
        DoctorTarget::Local
    ));
    args.profile = Some("fixture".into());
    assert!(matches!(
        doctor_target(&args, None, &hermes),
        DoctorTarget::Local
    ));
    args.remote = Some("explicit".into());
    assert!(matches!(doctor_target(&args, Some("other"), &hermes),
        DoctorTarget::Remote(name) if name == "explicit"));
}
