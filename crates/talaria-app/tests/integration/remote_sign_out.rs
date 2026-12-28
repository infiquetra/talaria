//! Signing out of a remote gateway: what the gateway is asked, and when the tokens go.

use hermes_client::remote::{RemoteConfig, RemoteName, TokenSet, TokenStore};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use talaria_app::remote_store::{
    PairingSlot, Remotes, SignedOut, add_remote, commit_paired_remote, logout_remote, remove_remote,
};

/// The status and the body of an answer, or nothing for a gateway that stays silent.
type Answer = Option<(u16, Value)>;

/// A gateway that notes what it is asked.
struct Stand {
    base: url::Url,
    seen: Arc<Mutex<Vec<(String, Value)>>>,
}

impl Stand {
    fn start(answer: impl Fn() -> Answer + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/hermes", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let notes = Arc::clone(&seen);
        std::thread::spawn(move || {
            let mut silent = Vec::new();
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let Some(request) = read(&stream) else {
                    continue;
                };
                notes.lock().unwrap().push(request);
                match answer() {
                    Some((status, body)) => {
                        let body = body.to_string();
                        let head = format!(
                            "HTTP/1.1 {status} x\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all((head + &body).as_bytes());
                    }
                    // Dropping the connection would be an answer too.
                    None => silent.push(stream),
                }
            }
        });
        Self {
            base: base.parse().unwrap(),
            seen,
        }
    }

    fn ending() -> Self {
        Self::start(|| Some((200, json!({"revoked": true}))))
    }

    fn silent() -> Self {
        Self::start(|| None)
    }

    fn seen(&self) -> Vec<(String, Value)> {
        self.seen.lock().unwrap().clone()
    }

    /// The request that ends the login with these tokens.
    fn ends(tokens: &str) -> (String, Value) {
        (
            "POST /hermes/auth/native/logout HTTP/1.1".into(),
            json!({
                "login_id": format!("native:{tokens}"),
                "token": format!("{tokens}-refresh"),
                "access_token": format!("{tokens}-access"),
            }),
        )
    }
}

fn read(stream: &TcpStream) -> Option<(String, Value)> {
    let mut reader = BufReader::new(stream);
    let mut first = String::new();
    reader.read_line(&mut first).ok()?;
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        if line.trim().is_empty() {
            break;
        }
        let (name, value) = line.split_once(':')?;
        if name.eq_ignore_ascii_case("content-length") {
            length = value.trim().parse().ok()?;
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
    Some((first.trim().to_owned(), body))
}

fn work(base: &url::Url) -> RemoteConfig {
    named("work", base)
}

fn named(name: &str, base: &url::Url) -> RemoteConfig {
    RemoteConfig {
        name: RemoteName::parse(name).unwrap(),
        base_url: base.clone(),
        provider: None,
    }
}

/// The tokens of the login `native:<name>`.
fn tokens(name: &str) -> TokenSet {
    let folder = tempfile::tempdir().unwrap();
    let store = TokenStore::new(folder.path(), RemoteName::parse("work").unwrap());
    write_tokens(&store, name);
    store.load().unwrap().unwrap()
}

fn write_tokens(store: &TokenStore, name: &str) {
    let path = store.path();
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path.parent().unwrap())
        .unwrap();
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .unwrap();
    let text = json!({
        "version": 1,
        "access_token": format!("{name}-access"),
        "refresh_token": format!("{name}-refresh"),
        "login_id": format!("native:{name}"),
        "expires_at": 4_102_444_800_i64,
        "provider": "basic",
        "user_id": "fixture",
        "saved_at": 1,
    });
    file.write_all(text.to_string().as_bytes()).unwrap();
}

/// Sign `work` in at `base` and give the file of its tokens.
fn sign_in(home: &Path, base: &url::Url, name: &str) -> TokenStore {
    commit_paired_remote(
        home,
        work(base),
        &tokens(name),
        PairingSlot::CreateOrSameUrl,
    )
    .unwrap();
    let remotes = Remotes::load(home).unwrap();
    remotes.signed_in_store(home, &work(base)).unwrap().unwrap()
}

fn copy(from: &Path, to: &Path) {
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            std::fs::DirBuilder::new()
                .mode(0o700)
                .create(&target)
                .unwrap();
            copy(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// The names of all sign-ins whose tokens are still on this computer.
fn left(home: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(home.join("remote-credentials")).unwrap() {
        let folder = entry.unwrap();
        if folder.path().join("remote-tokens/work.json").exists() {
            found.push(folder.file_name().into_string().unwrap());
        }
    }
    found
}

#[test]
fn the_gateway_ends_the_login_before_its_tokens_are_deleted() {
    for remove in [false, true] {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().to_owned();
        let (note, noted) = mpsc::channel();
        let gateway = Stand::start(move || {
            note.send(left(&folder).len()).unwrap();
            Some((200, json!({"revoked": true})))
        });
        sign_in(home.path(), &gateway.base, "first");
        if remove {
            remove_remote(home.path(), "work").unwrap();
        } else {
            logout_remote(home.path(), "work").unwrap();
        }
        assert_eq!(gateway.seen(), [Stand::ends("first")]);
        assert_eq!(noted.try_recv(), Ok(1), "asked while the tokens were there");
        assert!(left(home.path()).is_empty());
        let remotes = Remotes::load(home.path()).unwrap();
        assert!(remotes.sign_in_id("work").is_none());
        assert_eq!(remotes.get("work").is_err(), remove);
    }
}

#[test]
fn a_gateway_that_does_not_end_the_login_never_keeps_the_tokens_here() {
    let refused = |status, body: Value| Stand::start(move || Some((status, body.clone())));
    for gateway in [
        refused(404, json!({"detail": "Not Found"})),
        refused(500, Value::Null),
        refused(200, json!({"revoked": false})),
        refused(200, json!({"revoked": "yes"})),
        refused(307, Value::Null),
        Stand::silent(),
    ] {
        let home = tempfile::tempdir().unwrap();
        sign_in(home.path(), &gateway.base, "first");
        let started = Instant::now();
        let outcome = logout_remote(home.path(), "work").unwrap();
        assert!(started.elapsed() < Duration::from_secs(9));
        assert_eq!(outcome, SignedOut::Unconfirmed);
        let seen = gateway.seen();
        assert_eq!(seen[0], Stand::ends("first"));
        assert!(seen.iter().all(|(request, _)| !request.contains("refresh")));
        assert!(left(home.path()).is_empty());
        assert!(
            Remotes::load(home.path())
                .unwrap()
                .sign_in_id("work")
                .is_none()
        );
    }
}

#[test]
fn a_changed_address_ends_the_login_at_the_old_one_only() {
    let home = tempfile::tempdir().unwrap();
    let (old, new) = (Stand::ending(), Stand::ending());
    sign_in(home.path(), &old.base, "first");
    Remotes::load(home.path())
        .unwrap()
        .edit_remote(home.path(), work(&new.base), None, None)
        .unwrap();
    assert_eq!(old.seen(), [Stand::ends("first")]);
    assert!(left(home.path()).is_empty());
    sign_in(home.path(), &new.base, "second");
    logout_remote(home.path(), "work").unwrap();
    assert_eq!(old.seen().len(), 1);
    assert_eq!(new.seen(), [Stand::ends("second")]);
}

#[test]
fn a_change_that_was_cut_short_still_ends_the_login_at_its_own_address() {
    let home = tempfile::tempdir().unwrap();
    let (old, new) = (Stand::ending(), Stand::ending());
    sign_in(home.path(), &old.base, "first");
    // The new address was saved, and then the program was killed.
    let path = home.path().join("remotes.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    let cut = text
        .replace(old.base.as_str(), new.base.as_str())
        .replace("sign_in =", "pending_retirement =");
    std::fs::write(&path, cut).unwrap();
    sign_in(home.path(), &new.base, "second");
    assert_eq!(old.seen(), [Stand::ends("first")]);
    assert_eq!(new.seen(), []);
    assert_eq!(left(home.path()).len(), 1);
}

#[test]
fn a_new_sign_in_ends_the_one_it_replaces_and_not_itself() {
    let home = tempfile::tempdir().unwrap();
    let gateway = Stand::ending();
    sign_in(home.path(), &gateway.base, "first");
    let store = sign_in(home.path(), &gateway.base, "second");
    assert_eq!(gateway.seen(), [Stand::ends("first")]);
    assert_eq!(left(home.path()).len(), 1);
    assert!(store.load().unwrap() == Some(tokens("second")));
}

#[test]
fn a_sign_in_that_cannot_be_saved_does_not_stay_open_on_the_gateway() {
    let home = tempfile::tempdir().unwrap();
    let gateway = Stand::ending();
    sign_in(home.path(), &gateway.base, "first");
    let snapshot = Remotes::load(home.path()).unwrap();
    let cancelled = snapshot.commit_login(home.path(), "work", &tokens("second"), || true);
    assert!(cancelled.is_err());
    assert_eq!(gateway.seen(), [Stand::ends("second")]);
    assert_eq!(left(home.path()), [snapshot.sign_in_id("work").unwrap()]);
}

#[test]
fn tokens_that_were_renewed_meanwhile_are_the_ones_that_end() {
    let home = tempfile::tempdir().unwrap();
    let gateway = Stand::ending();
    let store = sign_in(home.path(), &gateway.base, "first");
    // Another program renews: it holds the lock from before its request until it has saved.
    let lock = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(store.lock_path())
        .unwrap();
    lock.lock().unwrap();
    let folder = home.path().to_owned();
    let sign_out = std::thread::spawn(move || logout_remote(&folder, "work").map(|_| ()));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(gateway.seen(), [], "the old tokens are not asked about");
    write_tokens(&store, "renewed");
    drop(lock);
    sign_out.join().unwrap().unwrap();
    assert_eq!(gateway.seen(), [Stand::ends("renewed")]);
    assert!(left(home.path()).is_empty());
}

#[test]
fn a_silent_gateway_does_not_hold_up_what_other_programs_do_with_their_remotes() {
    let home = tempfile::tempdir().unwrap();
    let gateway = Stand::silent();
    sign_in(home.path(), &gateway.base, "first");
    let folder = home.path().to_owned();
    let sign_out = std::thread::spawn(move || logout_remote(&folder, "work").map(|_| ()));
    let started = Instant::now();
    while gateway.seen().is_empty() {
        assert!(started.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    // Whoever kills the sign-out now finds the sign-in whole and can sign out again.
    let remotes = Remotes::load(home.path()).unwrap();
    let store = remotes
        .signed_in_store(home.path(), &work(&gateway.base))
        .unwrap()
        .unwrap();
    assert!(store.load().unwrap() == Some(tokens("first")));
    let asked = Instant::now();
    let other = "https://other.example/".parse().unwrap();
    add_remote(home.path(), named("other", &other), None).unwrap();
    assert!(asked.elapsed() < Duration::from_secs(1));
    assert!(!sign_out.is_finished());
    sign_out.join().unwrap().unwrap();
    let remotes = Remotes::load(home.path()).unwrap();
    assert!(remotes.sign_in_id("work").is_none());
    assert!(remotes.get("other").is_ok(), "the other change survives");
}

#[test]
fn a_sign_out_that_is_cut_short_never_leaves_an_unreadable_sign_in() {
    for remove in [false, true] {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().to_owned();
        let (note, noted) = mpsc::channel();
        // The sign-out needs `remotes.lock` for everything after the tokens, and waits for it.
        let gateway = Stand::start(move || {
            let lock = std::fs::File::open(folder.join("remotes.lock")).unwrap();
            lock.lock().unwrap();
            note.send(lock).unwrap();
            Some((200, json!({"revoked": true})))
        });
        sign_in(home.path(), &gateway.base, "first");
        let retire = if remove { remove_remote } else { logout_remote };
        let folder = home.path().to_owned();
        let sign_out = std::thread::spawn(move || retire(&folder, "work"));
        let lock = noted.recv_timeout(Duration::from_secs(5)).expect("asked");
        let started = Instant::now();
        while !left(home.path()).is_empty() {
            assert!(started.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }

        // What a kill leaves at this moment.
        let killed = tempfile::tempdir().unwrap();
        copy(home.path(), killed.path());
        drop(lock);
        assert_eq!(sign_out.join().unwrap(), Ok(SignedOut::Ended));

        let store = Remotes::load(killed.path())
            .unwrap()
            .signed_in_store(killed.path(), &work(&gateway.base))
            .expect("the record is readable")
            .expect("and it is still there");
        assert!(store.load().unwrap().is_none(), "signed out");
        assert_eq!(retire(killed.path(), "work"), Ok(SignedOut::NotSignedIn));
        assert_eq!(gateway.seen().len(), 1);
        for home in [home.path(), killed.path()] {
            let remotes = Remotes::load(home).unwrap();
            assert!(remotes.sign_in_id("work").is_none());
            assert_eq!(remotes.get("work").is_err(), remove);
        }
    }
}

#[test]
fn two_sign_outs_at_once_both_succeed() {
    for _ in 0..10 {
        let home = tempfile::tempdir().unwrap();
        let gateway = Stand::ending();
        sign_in(home.path(), &gateway.base, "first");
        let both: Vec<_> = (0..2)
            .map(|_| {
                let folder = home.path().to_owned();
                std::thread::spawn(move || logout_remote(&folder, "work").map(|_| ()))
            })
            .collect();
        for one in both {
            one.join().unwrap().unwrap();
        }
        assert_eq!(gateway.seen(), [Stand::ends("first")]);
        assert!(left(home.path()).is_empty());
        let text = std::fs::read_to_string(home.path().join("remotes.toml")).unwrap();
        assert!(!text.contains("sign_in") && !text.contains("pending"));
    }
}

#[test]
fn a_sign_in_that_a_killed_program_left_behind_is_ended_too() {
    let home = tempfile::tempdir().unwrap();
    let gateway = Stand::ending();
    let store = sign_in(home.path(), &gateway.base, "first");
    let used = store.path().parent().unwrap().parent().unwrap().to_owned();
    let orphan = home
        .path()
        .join("remote-credentials/work.0123456789abcdef0123456789abcdef");
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&orphan)
        .unwrap();
    std::fs::copy(used.join("gateway"), orphan.join("gateway")).unwrap();
    write_tokens(&TokenStore::new(&orphan, work(&gateway.base).name), "lost");
    logout_remote(home.path(), "work").unwrap();
    let seen = gateway.seen();
    assert_eq!(seen.len(), 2);
    assert!(seen.contains(&Stand::ends("first")) && seen.contains(&Stand::ends("lost")));
    assert!(left(home.path()).is_empty() && !orphan.exists());
}
