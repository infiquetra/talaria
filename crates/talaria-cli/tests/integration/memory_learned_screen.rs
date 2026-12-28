//! The Learned tab through the binary: a real editor process, a gateway that keeps entries, and
//! what is left on the disk afterwards.
#![cfg(unix)]

use crate::{
    mock_gateway::{StandaloneGateway, recorded_resume_snapshot},
    support::{Launch, Terminal, signal},
};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(10);
const SESSION: &str = "local-5ee5a14000000000000000000000000000000000000000000000000000000000";
const OLD: &str = "The build server is called alderwood.";
const OTHER: &str = "The owner prefers tabs over spaces.";
const STALE: &str = "memory node id is stale — refresh the graph";

/// An editor that saves what the test put into `next` and ends with the status in `status`. While
/// the file `hold` is there it stays open, but not for ever.
const EDITOR: &str = r#"
home=$(dirname "$0")
cp "$1" "$home/given"
ls -l "$1" | cut -c1-10 > "$home/mode"
printf '%s' "$1" > "$home/path"
[ -f "$home/next" ] && cat "$home/next" > "$1"
echo ready > "$home/open"
n=0
while [ -f "$home/hold" ] && [ $n -lt 300 ]; do n=$((n + 1)); sleep 0.1; done
exit "$(cat "$home/status" 2>/dev/null || echo 0)"
"#;

type Memories = Arc<Mutex<Vec<String>>>;

fn id(at: usize, text: &str) -> String {
    let sum = text.bytes().fold(7_u64, |sum, byte| {
        sum.wrapping_mul(1_099_511_628_211) ^ u64::from(byte)
    });
    format!("memory:memory:{at}:{:012x}", sum & 0xffff_ffff_ffff)
}

/// The place of the memory that an id names. A changed text has another id.
fn find(memories: &[String], wanted: &str) -> Option<usize> {
    (0..memories.len()).find(|at| {
        let own = id(*at, &memories[*at]);
        own.rsplit(':').next() == wanted.rsplit(':').next()
    })
}

struct Place {
    home: tempfile::TempDir,
    gateway: StandaloneGateway,
    terminal: Terminal,
    memories: Memories,
}

impl Place {
    fn open(size: (u16, u16)) -> Self {
        let home = tempfile::tempdir().unwrap();
        let root = home.path();
        let editor = root.join("editor/run.sh");
        for folder in [".talaria", "tmp", "editor"] {
            fs::create_dir(root.join(folder)).unwrap();
        }
        fs::write(&editor, EDITOR).unwrap();
        let config = format!(
            "[fleet]\nenabled = false\n[editor]\ncommand = \"/bin/sh '{}'\"\n",
            editor.display()
        );
        fs::write(root.join(".talaria/config.toml"), config).unwrap();
        let gateway = StandaloneGateway::start(root);
        let mut snapshot = recorded_resume_snapshot();
        snapshot["session_id"] = json!(SESSION);
        snapshot["stored_session_id"] = json!(SESSION);
        snapshot["prompts"] = json!([]);
        snapshot["running"] = json!(false);
        gateway.set_resume_snapshot(snapshot);
        let memories: Memories = Arc::new(Mutex::new(vec![OLD.into(), OTHER.into()]));
        serve(&gateway, &memories);
        let mut terminal = Launch::new(root)
            .args(&["--resume", SESSION, "--profile", "fixture"])
            .env("TALARIA_FLIGHT_DIR", root.join("flights").to_str().unwrap())
            .env("TMPDIR", root.join("tmp").to_str().unwrap())
            .size(size.0, size.1)
            .answer_queries()
            .spawn();
        assert!(terminal.wait_for_text("── Resumed:", WAIT));
        let mut place = Self {
            home,
            gateway,
            terminal,
            memories,
        };
        place.press("/memory-settings", "/memory-settings");
        // Letters and Enter in one piece could pass for pasted text.
        place.terminal.settle();
        std::thread::sleep(Duration::from_millis(250));
        place.press("\r", "Learned Memory · profile fixture");
        place.press("\t", OLD);
        // The newest one, which Hermes put at the end of its file, stands first.
        place.press("\x1b[B", "> memory");
        place.wait("the first memory is selected", |screen| {
            screen
                .lines()
                .any(|line| line.starts_with("> ") && line.contains(OLD))
        });
        place
    }
    fn wait(&self, what: &str, ready: impl Fn(&str) -> bool) {
        assert!(
            self.terminal.wait_screen(WAIT, ready),
            "{what}:\n{}",
            self.terminal.screen_text()
        );
    }
    fn press(&mut self, keys: &str, shown: &str) {
        self.terminal.type_keys(keys);
        self.wait(shown, |screen| {
            let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
            words(screen).contains(&words(shown))
        });
    }
    fn next(&self, name: &str, text: &str) {
        fs::write(self.home.path().join("editor").join(name), text).unwrap();
    }
    fn editor(&self, name: &str) -> String {
        fs::read_to_string(self.home.path().join("editor").join(name)).unwrap_or_default()
    }
    fn wait_for_editor(&self) {
        let open = self.home.path().join("editor/open");
        let deadline = Instant::now() + WAIT;
        while !open.exists() {
            assert!(Instant::now() < deadline, "the editor never opened");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    fn sent(&self, method: &str) -> Vec<Value> {
        self.gateway
            .configure_rest_recorded()
            .iter()
            .filter(|request| request.method == method)
            .map(|request| serde_json::from_slice(&request.body).unwrap())
            .collect()
    }
    fn memories(&self) -> Vec<String> {
        self.memories.lock().unwrap().clone()
    }
    /// The folders of editors that are still there.
    fn folders(&self) -> usize {
        fs::read_dir(self.home.path().join(".talaria/editing")).map_or(0, Iterator::count)
    }
    /// No file but those of the stand-ins has any of these words.
    fn assert_nowhere(&self, words: &[&str]) {
        let mut folders = vec![self.home.path().to_owned()];
        let mut files = 0;
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap().map(Result::unwrap) {
                let path = entry.path();
                let kind = entry.file_type().unwrap();
                if kind.is_dir() && !path.ends_with("editor") {
                    folders.push(path);
                } else if kind.is_file() {
                    files += 1;
                    let bytes = content(&path);
                    let text = String::from_utf8_lossy(&bytes);
                    for word in words {
                        assert!(!text.contains(word), "{word} is in {}", path.display());
                    }
                }
            }
        }
        assert!(files > 3, "the recording is among them");
    }
}

fn content(path: &PathBuf) -> Vec<u8> {
    let file = File::open(path).unwrap();
    let mut bytes = Vec::new();
    if path.extension().is_some_and(|name| name == "gz") {
        let _ = flate2::read::GzDecoder::new(file).read_to_end(&mut bytes);
    } else {
        let _ = file.take(1 << 26).read_to_end(&mut bytes);
    }
    bytes
}

/// What stock Hermes v1.1.1 answers on these routes.
fn serve(gateway: &StandaloneGateway, memories: &Memories) {
    gateway.configure_rest_route("GET", "/api/memory", |_| {
        (
            200,
            json!({"active": "", "providers": [], "builtin_files": {"memory": 80, "user": 0}}),
        )
    });
    gateway.configure_rest_route("GET", "/api/curator", |_| {
        (200, json!({"enabled": false, "paused": false}))
    });
    let held = memories.clone();
    gateway.configure_rest_route("GET", "/api/learning/graph", move |_| {
        let held = held.lock().unwrap();
        let nodes: Vec<_> = held
            .iter()
            .enumerate()
            .map(|(at, text)| {
                json!({"id": id(at, text), "label": text, "kind": "memory",
                    "memorySource": "memory", "timestamp": 1_798_000_000 + at, "category": "memory",
                    "useCount": 0, "state": "active", "createdBy": "memory", "pinned": false})
            })
            .collect();
        let cards: Vec<_> = held
            .iter()
            .enumerate()
            .map(|(at, text)| {
                json!({"source": "memory", "timestamp": 1_798_000_000 + at, "title": text,
                    "body": text, "fingerprint": id(at, text).rsplit(':').next()})
            })
            .collect();
        (
            200,
            json!({"nodes": nodes, "edges": [], "clusters": [], "memory": cards, "stats": {}}),
        )
    });
    let held = memories.clone();
    gateway.configure_rest_route("GET", "/api/learning/node", move |request| {
        let held = held.lock().unwrap();
        let query = request.path.split_once("?id=").unwrap().1;
        let wanted = query.split('&').next().unwrap().replace("%3A", ":");
        match find(&held, &wanted) {
            Some(at) => (
                200,
                json!({"ok": true, "kind": "memory", "id": wanted, "content": held[at]}),
            ),
            None => (404, json!({"detail": STALE})),
        }
    });
    for method in ["PUT", "DELETE"] {
        let held = memories.clone();
        gateway.configure_rest_route(method, "/api/learning/node", move |request| {
            let mut held = held.lock().unwrap();
            let body: Value = serde_json::from_slice(&request.body).unwrap();
            let Some(at) = find(&held, body["id"].as_str().unwrap()) else {
                return (400, json!({"detail": STALE}));
            };
            let said = match body["content"].as_str().map(str::trim) {
                Some(text) if text.chars().count() > 200 => {
                    let said = "Replacement would put memory at 4,628/2,200 chars. Shorten the \
                                new content.";
                    return (400, json!({"detail": said}));
                }
                Some(text) => {
                    held[at] = text.into();
                    "updated memory in MEMORY.md"
                }
                None => {
                    held.remove(at);
                    "deleted memory from MEMORY.md"
                }
            };
            (200, json!({"ok": true, "message": said}))
        });
    }
}

#[test]
fn a_memory_is_corrected_in_the_editor_of_the_person_and_only_a_change_is_sent() {
    let mut place = Place::open((40, 120));
    for text in [OLD.to_owned(), format!("{OLD}\n")] {
        place.next("next", &text);
        place.press("e", "You changed nothing, so nothing was sent.");
        place.press("\x1b[A", "> memory");
        place.press("\x1b[B", "> memory");
    }
    place.next("next", "");
    place.press("e", "The file came back empty.");
    assert!(place.sent("PUT").is_empty() && place.sent("DELETE").is_empty());

    assert_eq!(place.editor("given"), OLD);
    assert_eq!(place.editor("mode").trim(), "-rw-------");
    let path = PathBuf::from(place.editor("path"));
    let private = place.home.path().join(".talaria/editing");
    assert!(path.starts_with(&private), "{}", path.display());
    assert!(path.ends_with("MEMORY.md") && !path.exists());

    place.next("next", "  The build server is called birchwood.\n\n");
    place.press("e", "Saved. Hermes says: updated memory in MEMORY.md");
    let sent = place.sent("PUT");
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0]["content"],
        "  The build server is called birchwood.\n\n"
    );
    assert_eq!(
        place.memories(),
        ["The build server is called birchwood.", OTHER]
    );

    // A refusal keeps the text, with the sentence of Hermes above it.
    place.press("", "> memory The build server is called birchwood.");
    let long = "birchwood and more ".repeat(20);
    place.next("next", &long);
    place.press("e", "Shorten the new content.");
    place.press("", "+ birchwood and more");
    place.press("\x1b", "your text · Hermes does not have it");
    place.press("\x1b", "Resumed");
    place.press("/quit", "/quit");
    std::thread::sleep(Duration::from_millis(250));
    place.terminal.type_keys("\r");
    place.terminal.wait_exit(WAIT);
    let raw = String::from_utf8_lossy(&place.terminal.raw_output()).into_owned();
    let end = raw.rsplit("\u{1b}[?1049l").next().unwrap();
    assert!(end.contains("1 edited text of the Learned tab was never saved."));
    assert!(!end.contains("birchwood"), "{end}");
    assert_eq!(place.folders(), 0);
    place.assert_nowhere(&["alderwood", "birchwood", "prefers tabs"]);
}

#[test]
fn a_review_during_the_edit_never_moves_the_text_to_another_memory() {
    let mut place = Place::open((24, 60));
    place.next("next", "My words about oakwood.");
    place.next("hold", "");
    place.terminal.type_keys("e");
    place.wait_for_editor();
    // The review removes the memory, so the next one stands in its place.
    place.memories.lock().unwrap().remove(0);
    fs::remove_file(place.home.path().join("editor/hold")).unwrap();
    place.press("", "Copy it to use it elsewhere. My words about oakwood.");
    let screen = place.terminal.screen_text();
    assert!(!screen.contains("send yours"), "{screen}");
    place.press("\x13", "There is no entry to send this text to.");
    place.terminal.settle();
    assert!(place.sent("PUT").is_empty());
    assert_eq!(place.memories(), [OTHER]);
    signal(place.terminal.pid(), "-TERM");
    place.terminal.wait_exit(WAIT);
    place.assert_nowhere(&["alderwood", "oakwood", "prefers tabs"]);
}

#[test]
fn a_removal_asks_and_removes_only_the_chosen_memory() {
    let mut place = Place::open((40, 120));
    place.press("d", "gone for good");
    place.press("\r", "e correct");
    assert!(place.sent("DELETE").is_empty());
    place.press("d", "gone for good");
    place.press("\x1b[C", "> [ Remove ]");
    place.press("\r", "The memory was removed from MEMORY.md.");
    assert_eq!(place.memories(), [OTHER]);
    assert_eq!(place.sent("DELETE").len(), 1);
}

/// Removing the text wins over keeping it when nobody is there to see it.
#[test]
fn a_terminal_that_closes_during_the_edit_leaves_no_text_behind() {
    for name in ["-HUP", "-TERM"] {
        let mut place = Place::open((40, 120));
        place.next("next", "Words about oakwood.");
        place.next("hold", "");
        place.terminal.type_keys("e");
        place.wait_for_editor();
        assert_eq!(place.folders(), 1);
        signal(place.terminal.pid(), name);
        place.terminal.wait_exit(WAIT);
        assert_eq!(place.folders(), 0, "{name}");
        let _ = fs::remove_file(place.home.path().join("editor/hold"));
        assert!(place.sent("PUT").is_empty());
        place.assert_nowhere(&["alderwood", "oakwood", "prefers tabs"]);
    }
}

#[test]
fn no_text_of_the_tab_is_in_a_recording_or_beside_it() {
    let mut place = Place::open((40, 120));
    place.press("\r", "scroll");
    place.press("c", "opied");
    place.press("d", "gone for good");
    place.press("\x1b", "correct");
    place.next("next", "Words about oakwood.");
    place.next("status", "3");
    place.press("e", "ended with an error after it saved the file");
    place.press("c", "opied");
    place.press("\x1b", "your text · Hermes does not have it");
    place.press("\x1b", "Resumed");
    signal(place.terminal.pid(), "-TERM");
    place.terminal.wait_exit(WAIT);
    // The clipboard gets the text in another alphabet.
    let encoded = "VGhlIGJ1aWxkIHNlcnZlc";
    let raw = String::from_utf8_lossy(&place.terminal.raw_output()).into_owned();
    assert!(raw.contains(encoded), "the copy reached the terminal");
    place.assert_nowhere(&[
        "alderwood",
        "oakwood",
        "prefers tabs",
        encoded,
        "V29yZHMgYWJvdX",
    ]);
    let flights = place.home.path().join("flights");
    assert!(Path::new(&flights).is_dir());
}
