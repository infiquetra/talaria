//! Gateway calls for mentions, images, files and submit. Issue 224.

use crate::mock_gateway;

use std::collections::BTreeSet;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hermes_client::{CallError, Client, RpcError};
use hermes_contract::methods::canonical::{self, prompt_submit};
use hermes_contract::methods::legacy::{
    clipboard_paste, complete_path, file_attach, image_attach, image_detach, input_detect_drop,
    paste_collapse, pdf_attach,
};
use hermes_contract::schemas::{
    CanonicalAttachedImageResult, CompletionItem, CompletionItemsResult, FileAttachResult,
};
use mock_gateway::MockGateway;
use serde_json::{Value, json};
use talaria_app::attachments::{
    AttachmentEffect, AttachmentEvent, AttachmentService, AttachmentsState, Feature, SubmitOutcome,
    refusal_notice,
};
use talaria_app::clipboard::{ClipboardImageReader, CommandError, CommandRunner, Platform};
use talaria_app::sessions::{SessionService, submit_frame};
use talaria_core::attachments::{
    Attachment, ChipId, CollapseRule, CompletionRequest, DropCandidate,
};
use talaria_core::session::{Effect, SessionId};

struct Idle;

impl CommandRunner for Idle {
    fn run(
        &self,
        program: &str,
        args: &[&str],
        stdout_to: Option<&Path>,
        timeout: Duration,
    ) -> Result<talaria_app::clipboard::CommandOutput, CommandError> {
        let _ = (program, args, stdout_to, timeout);
        Err(CommandError::NotFound)
    }
}

fn reader() -> ClipboardImageReader {
    ClipboardImageReader::new(Arc::new(Idle), Platform::Other, false)
}

fn service(
    client: Client,
    log: &Arc<Mutex<Vec<AttachmentEvent>>>,
    home: PathBuf,
) -> AttachmentService {
    let log = Arc::clone(log);
    AttachmentService::new(
        Some(client),
        Box::new(move |event| log.lock().expect("event log").push(event)),
        reader(),
        home,
    )
}

fn keys_of(value: &Value) -> BTreeSet<String> {
    value
        .as_object()
        .expect("params object")
        .keys()
        .cloned()
        .collect()
}

fn session() -> SessionId {
    SessionId::new("local-session-1")
}

async fn settle() {
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
}

async fn settle_until(mut ready: impl FnMut() -> bool) {
    let started = std::time::Instant::now();
    while !ready() {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "attachment task did not finish"
        );
        tokio::task::yield_now().await;
    }
    settle().await;
}

fn decode_base64(text: &str) -> Vec<u8> {
    fn value(byte: u8) -> u8 {
        match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => panic!("content_base64 is not standard base64"),
        }
    }
    assert!(!text.starts_with("data:"), "content_base64 must be plain");
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut index = 0;
    while index + 1 < bytes.len() {
        let b0 = value(bytes[index]);
        let b1 = value(bytes[index + 1]);
        out.push((b0 << 2) | (b1 >> 4));
        if bytes.get(index + 2).is_none_or(|byte| *byte == b'=') {
            break;
        }
        let b2 = value(bytes[index + 2]);
        out.push((b1 << 4) | (b2 >> 2));
        if bytes.get(index + 3).is_none_or(|byte| *byte == b'=') {
            break;
        }
        let b3 = value(bytes[index + 3]);
        out.push((b2 << 6) | b3);
        index += 4;
    }
    out
}

fn uuid_filename(name: &str, ext: &str) -> bool {
    let Some((stem, found)) = name.rsplit_once('.') else {
        return false;
    };
    found == ext
        && stem.len() == 36
        && stem.chars().filter(|c| *c == '-').count() == 4
        && stem
            .chars()
            .all(|c| c == '-' || (c.is_ascii_hexdigit() && !c.is_ascii_uppercase()))
}

fn image_result(mime: &str) -> Value {
    let result = CanonicalAttachedImageResult {
        attached: true,
        bytes: None,
        count: None,
        height: None,
        message: None,
        mime: mime.to_string(),
        name: None,
        path: Some("<tmp>/cache/red.png".to_string()),
        remainder: None,
        text: None,
        token_estimate: None,
        width: None,
    };
    serde_json::to_value(result).expect("image result")
}

fn png_bytes() -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/red-1x1.png");
    std::fs::read(path).expect("red image")
}

/// `complete.path` sends exactly `session_id` and `word`, waits 2 s, and a later generation wins.
#[tokio::test]
async fn complete_path_frame_and_stale_reply() {
    let (gateway, client, _inbound) = MockGateway::start().await;
    tokio::time::pause();
    let log = Arc::new(Mutex::new(Vec::new()));
    let attachment = service(client, &log, PathBuf::from("/srv/talaria-home"));
    let session = session();
    let first = CompletionItemsResult {
        items: vec![CompletionItem {
            text: "@file:first.py".to_string(),
            display: "first.py".to_string(),
            meta: String::new(),
            kind: None,
        }],
    };
    let second = CompletionItemsResult {
        items: vec![CompletionItem {
            text: "@file:second.py".to_string(),
            display: "second.py".to_string(),
            meta: String::new(),
            kind: None,
        }],
    };
    gateway.push_result_after(
        Duration::from_millis(200),
        serde_json::to_value(first).expect("first"),
    );
    gateway.push_result_after(
        Duration::from_millis(10),
        serde_json::to_value(second).expect("second"),
    );

    attachment.execute(AttachmentEffect::Complete {
        session: session.clone(),
        request: CompletionRequest {
            word: "@calc".to_string(),
            generation: 1,
        },
    });
    attachment.execute(AttachmentEffect::Complete {
        session: session.clone(),
        request: CompletionRequest {
            word: "@cal".to_string(),
            generation: 2,
        },
    });
    settle_until(|| gateway.requests(complete_path::NAME).len() == 2).await;
    let calls = gateway.requests(complete_path::NAME);
    assert_eq!(calls.len(), 2);
    for (call, word) in calls.iter().zip(["@calc", "@cal"]) {
        assert_eq!(
            keys_of(&call.params),
            BTreeSet::from(["session_id".to_string(), "word".to_string()])
        );
        assert_eq!(call.params["session_id"], session.as_str());
        assert_eq!(call.params["word"], word);
    }
    tokio::time::advance(Duration::from_millis(20)).await;
    settle_until(|| {
        log.lock()
            .expect("event log")
            .iter()
            .any(|event| matches!(event, AttachmentEvent::Completions { generation: 2, .. }))
    })
    .await;
    tokio::time::advance(Duration::from_millis(200)).await;
    settle_until(|| log.lock().expect("event log").len() == 2).await;
    let mut mention = talaria_core::attachments::MentionState::new();
    let now = std::time::Instant::now();
    mention.on_edit("@calc", 5, now);
    mention.on_edit("@cal", 4, now);
    for event in log.lock().expect("event log").iter() {
        if let AttachmentEvent::Completions {
            generation, items, ..
        } = event
        {
            mention.on_items(*generation, items.clone());
        }
    }
    let view = mention.view(std::time::Instant::now());
    let shown: Vec<&str> = view.rows.iter().map(|(text, _)| text.as_str()).collect();
    assert!(shown.contains(&"second.py"), "{shown:?}");
    assert!(!shown.contains(&"first.py"), "{shown:?}");

    gateway.set_silent(complete_path::NAME, true);
    log.lock().expect("event log").clear();
    attachment.execute(AttachmentEffect::Complete {
        session,
        request: CompletionRequest {
            word: "@slow".to_string(),
            generation: 3,
        },
    });
    settle_until(|| gateway.requests(complete_path::NAME).len() == 3).await;
    tokio::time::advance(Duration::from_millis(1_999)).await;
    settle().await;
    assert!(
        log.lock().expect("event log").is_empty(),
        "the completion wait is 2 s"
    );
    tokio::time::advance(Duration::from_millis(2)).await;
    settle_until(|| !log.lock().expect("event log").is_empty()).await;
    match log.lock().expect("event log").as_slice() {
        [
            AttachmentEvent::CompletionFailed {
                reason, generation, ..
            },
        ] => {
            assert_eq!(*generation, 3);
            assert_eq!(reason, "Hermes did not answer in time.");
        }
        other => panic!("expected a completion failure, got {other:?}"),
    }
}

/// `image.attach_bytes` sends three keys, plain base64, a sniffed filename, and waits 30 s.
#[tokio::test]
async fn image_attach_bytes_frame() {
    let (gateway, client, _inbound) = MockGateway::start().await;
    tokio::time::pause();
    let log = Arc::new(Mutex::new(Vec::new()));
    let attachment = service(client, &log, PathBuf::from("/srv/talaria-home"));
    let session = session();
    gateway.push_result(image_result("image/png"));
    gateway.push_result(image_result("image/jpeg"));
    let png = png_bytes();

    attachment.execute(AttachmentEffect::AttachImage {
        session: session.clone(),
        chip: ChipId(1),
        bytes: png.clone(),
        ext: "png",
    });
    settle_until(|| log.lock().expect("event log").len() == 1).await;
    let calls = gateway.requests(canonical::image_attach_bytes::NAME);
    assert_eq!(calls.len(), 1);
    assert_eq!(
        keys_of(&calls[0].params),
        BTreeSet::from([
            "session_id".to_string(),
            "content_base64".to_string(),
            "filename".to_string(),
        ])
    );
    assert_eq!(calls[0].params["session_id"], session.as_str());
    let encoded = calls[0].params["content_base64"].as_str().expect("base64");
    assert_eq!(decode_base64(encoded), png);
    let filename = calls[0].params["filename"].as_str().expect("filename");
    assert!(uuid_filename(filename, "png"), "{filename}");

    attachment.execute(AttachmentEffect::AttachImage {
        session: session.clone(),
        chip: ChipId(2),
        bytes: b"\xff\xd8\xff".to_vec(),
        ext: "png",
    });
    settle_until(|| log.lock().expect("event log").len() == 2).await;
    let calls = gateway.requests(canonical::image_attach_bytes::NAME);
    let filename = calls[1].params["filename"].as_str().expect("filename");
    assert!(uuid_filename(filename, "jpg"), "{filename}");
    assert_eq!(
        decode_base64(calls[1].params["content_base64"].as_str().unwrap()),
        b"\xff\xd8\xff"
    );

    gateway.set_silent(canonical::image_attach_bytes::NAME, true);
    log.lock().expect("event log").clear();
    attachment.execute(AttachmentEffect::AttachImage {
        session,
        chip: ChipId(3),
        bytes: png,
        ext: "png",
    });
    settle_until(|| gateway.requests(canonical::image_attach_bytes::NAME).len() == 3).await;
    tokio::time::advance(Duration::from_secs(29)).await;
    settle().await;
    assert!(
        log.lock().expect("event log").is_empty(),
        "the image wait is 30 s"
    );
    tokio::time::advance(Duration::from_secs(1)).await;
    tokio::time::advance(Duration::from_millis(1)).await;
    settle_until(|| !log.lock().expect("event log").is_empty()).await;
    match log.lock().expect("event log").as_slice() {
        [AttachmentEvent::AttachFailed { notice, chip, .. }] => {
            assert_eq!(*chip, Some(ChipId(3)));
            assert_eq!(
                notice,
                "The attachment may not have reached Hermes; attach it again."
            );
        }
        other => panic!("expected an attach failure, got {other:?}"),
    }
}

fn sparse(path: &Path, len: u64, prefix: &[u8]) {
    let mut file = std::fs::File::create(path).expect("create");
    use std::io::Write;
    file.write_all(prefix).expect("prefix");
    file.set_len(len).expect("length");
}

struct ModeGuard(PathBuf);

impl Drop for ModeGuard {
    fn drop(&mut self) {
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o644));
    }
}

fn refusal_notice_of(events: &[AttachmentEvent]) -> String {
    events
        .iter()
        .find_map(|event| match event {
            AttachmentEvent::DropRefused { notice, .. } => Some(notice.clone()),
            _ => None,
        })
        .expect("a refusal")
}

/// Size, type, permission and credential checks refuse before any gateway call.
#[tokio::test]
async fn drop_checks_and_refusals_without_call() {
    let (gateway, client, _inbound) = MockGateway::start().await;
    tokio::time::pause();
    let home_dir = tempfile::tempdir().expect("home");
    let project = tempfile::tempdir().expect("project");
    let log = Arc::new(Mutex::new(Vec::new()));
    let attachment = service(client, &log, home_dir.path().to_path_buf());
    let session = session();
    let big_image = project.path().join("big.png");
    sparse(&big_image, 20 * 1024 * 1024 + 1, b"\x89PNG\r\n\x1a\n");
    let bmp = project.path().join("x.png");
    std::fs::write(&bmp, b"BM").expect("bmp");
    let svg = project.path().join("pic.svg");
    std::fs::write(&svg, b"<svg></svg>").expect("svg");
    let big_file = project.path().join("big.txt");
    sparse(&big_file, 50 * 1024 * 1024 + 1, b"hello");
    let locked_dir = project.path().join("locked");
    std::fs::create_dir(&locked_dir).expect("locked dir");
    let locked = locked_dir.join("notes.txt");
    std::fs::write(&locked, b"secret").expect("locked");
    let _guard = ModeGuard(locked.clone());
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).expect("mode");
    let ssh = home_dir.path().join(".ssh/id_ed25519");
    std::fs::create_dir_all(ssh.parent().expect("ssh dir")).expect("ssh dir");
    std::fs::write(&ssh, b"key").expect("key");
    let env = project.path().join(".env");
    std::fs::write(&env, b"TOKEN=1").expect("env");
    std::fs::write(project.path().join("notes.txt"), b"hello").expect("notes");
    let folder = project.path().join("subdir");
    std::fs::create_dir(&folder).expect("folder");
    let winner = project.path().join("winner.txt");
    std::fs::write(&winner, b"win").expect("winner");

    let run = |path: PathBuf, original: &str| {
        log.lock().expect("event log").clear();
        attachment.execute(AttachmentEffect::ResolveDrop {
            session: session.clone(),
            folder: project.path().to_path_buf(),
            candidates: vec![DropCandidate {
                path,
                remainder: String::new(),
            }],
            original: original.to_string(),
        });
    };

    run(big_image, "big.png");
    settle_until(|| !log.lock().expect("event log").is_empty()).await;
    assert_eq!(
        refusal_notice_of(&log.lock().expect("log")),
        "That image is larger than 20 MiB."
    );
    run(bmp, "x.png");
    settle_until(|| !log.lock().expect("event log").is_empty()).await;
    assert_eq!(
        refusal_notice_of(&log.lock().expect("log")),
        "Hermes accepts PNG, JPEG, GIF and WebP images."
    );
    run(svg, "pic.svg");
    settle_until(|| !log.lock().expect("event log").is_empty()).await;
    assert_eq!(
        refusal_notice_of(&log.lock().expect("log")),
        "Hermes accepts PNG, JPEG, GIF and WebP images."
    );
    run(big_file, "big.txt");
    settle_until(|| !log.lock().expect("event log").is_empty()).await;
    assert_eq!(
        refusal_notice_of(&log.lock().expect("log")),
        "Talaria attaches files up to 50 MiB."
    );
    run(locked, "notes.txt");
    settle_until(|| !log.lock().expect("event log").is_empty()).await;
    assert_eq!(
        refusal_notice_of(&log.lock().expect("log")),
        "Talaria cannot read notes.txt."
    );
    run(ssh, "id_ed25519");
    settle_until(|| !log.lock().expect("event log").is_empty()).await;
    assert_eq!(
        refusal_notice_of(&log.lock().expect("log")),
        "Talaria does not attach credential files."
    );
    run(env, ".env");
    settle_until(|| !log.lock().expect("event log").is_empty()).await;
    assert_eq!(
        refusal_notice_of(&log.lock().expect("log")),
        "Talaria does not attach credential files."
    );
    assert!(
        gateway
            .requests(canonical::image_attach_bytes::NAME)
            .is_empty()
    );
    assert!(gateway.requests(file_attach::NAME).is_empty());

    log.lock().expect("event log").clear();
    let missing = PathBuf::from("/srv/talaria-missing/nope.txt");
    attachment.execute(AttachmentEffect::ResolveDrop {
        session: session.clone(),
        folder: project.path().to_path_buf(),
        candidates: vec![DropCandidate {
            path: missing,
            remainder: String::new(),
        }],
        original: "/srv/talaria-missing/nope.txt".to_string(),
    });
    settle_until(|| !log.lock().expect("event log").is_empty()).await;
    assert!(matches!(
        log.lock().expect("log").as_slice(),
        [AttachmentEvent::DropNotAFile { original, .. }] if original == "/srv/talaria-missing/nope.txt"
    ));

    log.lock().expect("event log").clear();
    attachment.execute(AttachmentEffect::ResolveDrop {
        session: session.clone(),
        folder: project.path().to_path_buf(),
        candidates: vec![DropCandidate {
            path: folder.clone(),
            remainder: String::new(),
        }],
        original: folder.display().to_string(),
    });
    settle_until(|| !log.lock().expect("event log").is_empty()).await;
    assert!(matches!(
        log.lock().expect("log").as_slice(),
        [AttachmentEvent::DropNotAFile { .. }]
    ));

    log.lock().expect("event log").clear();
    attachment.execute(AttachmentEffect::ResolveDrop {
        session: session.clone(),
        folder: project.path().to_path_buf(),
        candidates: vec![DropCandidate {
            path: PathBuf::from("./notes.txt"),
            remainder: String::new(),
        }],
        original: "./notes.txt".to_string(),
    });
    settle_until(|| !log.lock().expect("event log").is_empty()).await;
    match log.lock().expect("log").as_slice() {
        [AttachmentEvent::DropFile { path, .. }] => {
            assert_eq!(path, &project.path().join("notes.txt"));
        }
        other => panic!("relative path resolves in the session folder, got {other:?}"),
    }

    log.lock().expect("event log").clear();
    attachment.execute(AttachmentEffect::ResolveDrop {
        session,
        folder: project.path().to_path_buf(),
        candidates: vec![
            DropCandidate {
                path: folder,
                remainder: "winner.txt".to_string(),
            },
            DropCandidate {
                path: winner.clone(),
                remainder: String::new(),
            },
        ],
        original: format!("{} winner.txt", project.path().display()),
    });
    settle_until(|| !log.lock().expect("event log").is_empty()).await;
    match log.lock().expect("log").as_slice() {
        [AttachmentEvent::DropFile { path, .. }] => assert_eq!(path, &winner),
        other => panic!("the folder is skipped and the file wins, got {other:?}"),
    }
    assert!(
        gateway
            .requests(canonical::image_attach_bytes::NAME)
            .is_empty()
    );
    assert!(gateway.requests(file_attach::NAME).is_empty());
}

fn file_result(name: &str, uploaded: bool, ref_text: &str) -> Value {
    let result = FileAttachResult {
        attached: true,
        name: name.to_string(),
        path: "<tmp>/cache/notes.txt".to_string(),
        ref_path: "notes.txt".to_string(),
        ref_text: ref_text.to_string(),
        uploaded,
    };
    serde_json::to_value(result).expect("file result")
}

/// `file.attach` inserts `ref_text`, or a sanitized file label when the file was copied.
#[tokio::test]
async fn file_attach_inside_and_outside() {
    let (gateway, client, _inbound) = MockGateway::start().await;
    tokio::time::pause();
    let dir = tempfile::tempdir().expect("dir");
    let log = Arc::new(Mutex::new(Vec::new()));
    let attachment = service(client, &log, PathBuf::from("/srv/talaria-home"));
    let session = session();
    let inside = dir.path().join("notes.txt");
    std::fs::write(&inside, b"hello").expect("notes");
    gateway.push_result(file_result("notes.txt", false, "@file:notes.txt"));
    gateway.push_result(file_result("a\u{1b}b.txt", true, "@file:a b.txt"));

    attachment.execute(AttachmentEffect::AttachFile {
        session: session.clone(),
        path: inside.clone(),
        remainder: String::new(),
    });
    settle_until(|| !log.lock().expect("event log").is_empty()).await;
    let calls = gateway.requests(file_attach::NAME);
    assert_eq!(calls.len(), 1);
    assert_eq!(
        keys_of(&calls[0].params),
        BTreeSet::from(["session_id".to_string(), "path".to_string()])
    );
    assert_eq!(calls[0].params["session_id"], session.as_str());
    let canonical = std::fs::canonicalize(&inside).expect("canonical notes");
    assert_eq!(
        calls[0].params["path"],
        canonical.to_str().expect("canonical path")
    );
    assert!(inside.is_absolute());
    match log.lock().expect("log").as_slice() {
        [
            AttachmentEvent::FileAttached {
                name,
                ref_text,
                uploaded,
                ..
            },
        ] => {
            assert_eq!(name, "notes.txt");
            assert_eq!(ref_text, "@file:notes.txt");
            assert!(!uploaded);
        }
        other => panic!("expected the reference text, got {other:?}"),
    }

    log.lock().expect("event log").clear();
    let outside = dir.path().join("outside.txt");
    std::fs::write(&outside, b"out").expect("outside");
    attachment.execute(AttachmentEffect::AttachFile {
        session,
        path: outside,
        remainder: " please".to_string(),
    });
    settle_until(|| !log.lock().expect("event log").is_empty()).await;
    match log.lock().expect("log").as_slice() {
        [
            AttachmentEvent::FileAttached {
                name,
                uploaded,
                remainder,
                ..
            },
        ] => {
            assert_eq!(name, "a\u{241b}b.txt");
            assert!(*uploaded);
            assert_eq!(remainder, " please");
            assert!(!name.contains('\u{1b}'));
        }
        other => panic!("expected a sanitized file name, got {other:?}"),
    }
}

fn rpc(code: i64, reason: &str) -> CallError {
    CallError::Rpc(RpcError {
        code,
        message: reason.to_string(),
        reason: Some(reason.to_string()),
        data: None,
    })
}

/// Each gateway refusal becomes the sentence for that row.
#[test]
fn refusals_map_to_notices() {
    let rows = [
        (
            rpc(4001, "invalid_params"),
            Feature::ImageAttach,
            "Hermes could not accept that attachment (unsupported or damaged).",
        ),
        (
            rpc(4001, "permission_denied"),
            Feature::FileAttach,
            "This session is not attached on this connection yet; try again in a moment.",
        ),
        (
            rpc(4001, "storage_unavailable"),
            Feature::ImageAttach,
            "Hermes could not store the attachment (disk or permissions).",
        ),
        (
            rpc(5001, "disk"),
            Feature::FileAttach,
            "Hermes could not store the attachment (disk or permissions).",
        ),
        (
            rpc(4001, "not_found"),
            Feature::ImageAttach,
            "Hermes does not know this session.",
        ),
        (
            rpc(-32601, "method_not_found"),
            Feature::Completion,
            "This Hermes gateway does not support @ completion.",
        ),
        (
            rpc(-32601, "method_not_found"),
            Feature::FileAttach,
            "This Hermes gateway does not support file attachments.",
        ),
        (
            rpc(-32601, "method_not_found"),
            Feature::ImageAttach,
            "This Hermes gateway does not support image attachments.",
        ),
        (
            CallError::TimedOut {
                method: canonical::image_attach_bytes::NAME.to_string(),
                after: Duration::from_secs(30),
            },
            Feature::ImageAttach,
            "The attachment may not have reached Hermes; attach it again.",
        ),
        (
            CallError::Unknown {
                method: file_attach::NAME.to_string(),
            },
            Feature::FileAttach,
            "The attachment may not have reached Hermes; attach it again.",
        ),
        (
            rpc(4001, "nope"),
            Feature::ImageAttach,
            "Hermes refused: nope",
        ),
    ];
    for (error, feature, sentence) in rows {
        assert_eq!(refusal_notice(&error, feature), sentence, "{error:?}");
    }
}

/// An empty attachment list is omitted. Two images stay in text order. Outcomes do not retry.
#[test]
fn submit_attachments_and_outcomes() {
    let empty = submit_frame("local-session-1", "hello", "sub-1", &[]);
    assert!(empty.get("attachments").is_none());
    assert!(empty.get("queued").is_none());
    let encoded = empty.to_string();
    assert!(!encoded.contains("queued"));
    assert!(!encoded.contains("unattended"));
    assert_eq!(
        keys_of(&empty),
        BTreeSet::from([
            "session_id".to_string(),
            "text".to_string(),
            "submission_id".to_string(),
        ])
    );

    let ordered = submit_frame(
        "local-session-1",
        "[Image #2] then [Image #1]",
        "sub-1",
        &[
            Attachment {
                path: "<tmp>/cache/b.png".to_string(),
                mime: "image/png".to_string(),
            },
            Attachment {
                path: "<tmp>/cache/a.png".to_string(),
                mime: "image/jpeg".to_string(),
            },
        ],
    );
    assert!(ordered.get("queued").is_none());
    assert!(!ordered.to_string().contains("unattended"));
    assert_eq!(ordered["attachments"][0]["path"], "<tmp>/cache/b.png");
    assert_eq!(ordered["attachments"][1]["path"], "<tmp>/cache/a.png");

    let mut state = AttachmentsState::new(CollapseRule::HERMES_DEFAULT, 16 * 1024 * 1024);
    let plain = state.on_submit("hello").expect("plain text submits");
    assert_eq!(plain.text, "hello");
    assert!(plain.attachments.is_empty());

    let session = session();
    let (first, _) = state.chips.begin_image("", &session).expect("image");
    state.chips.image_ready(
        first,
        "<tmp>/cache/a.png".to_string(),
        "image/png".to_string(),
    );
    let (second, _) = state
        .chips
        .begin_image("[Image #1]", &session)
        .expect("image");
    state.chips.image_ready(
        second,
        "<tmp>/cache/b.png".to_string(),
        "image/png".to_string(),
    );
    let draft = "[Image #2] then [Image #1]";
    let expanded = state.on_submit(draft).expect("ready images submit");
    assert_eq!(expanded.attachments[0].path, "<tmp>/cache/b.png");
    assert_eq!(expanded.attachments[1].path, "<tmp>/cache/a.png");
    assert!(!expanded.text.is_empty());

    let _ = state.on_submit_outcome(SubmitOutcome::Receipt);
    let sent = state.on_submit(draft).expect("sent labels are plain");
    assert!(sent.attachments.is_empty());

    let mut kept = AttachmentsState::new(CollapseRule::HERMES_DEFAULT, 16 * 1024 * 1024);
    let (id, _) = kept.chips.begin_image("", &session).expect("image");
    kept.chips
        .image_ready(id, "<tmp>/cache/a.png".to_string(), "image/png".to_string());
    let _ = kept.on_submit("[Image #1]");
    let effects = kept.on_submit_outcome(SubmitOutcome::Refused {
        reason: "permission_denied".to_string(),
    });
    assert!(effects.iter().all(|effect| !matches!(
        effect,
        AttachmentEffect::Notice(text) if text.contains("no longer has")
    )));
    let again = kept.on_submit("[Image #1]").expect("still ready");
    assert_eq!(again.attachments.len(), 1);

    let effects = kept.on_submit_outcome(SubmitOutcome::Refused {
        reason: "invalid_params".to_string(),
    });
    assert!(effects.iter().any(|effect| matches!(
        effect,
        AttachmentEffect::Notice(text)
            if text == "Hermes no longer has the attached images; attach them again."
    )));
    let plain = kept.on_submit("[Image #1]").expect("labels became plain");
    assert!(plain.attachments.is_empty());

    let mut lost = AttachmentsState::new(CollapseRule::HERMES_DEFAULT, 16 * 1024 * 1024);
    let (id, _) = lost.chips.begin_image("", &session).expect("image");
    lost.chips
        .image_ready(id, "<tmp>/cache/a.png".to_string(), "image/png".to_string());
    let _ = lost.on_submit("[Image #1]");
    let effects = lost.on_submit_outcome(SubmitOutcome::Unknown);
    assert!(effects.is_empty());
    let still = lost
        .on_submit("[Image #1]")
        .expect("a lost reply keeps the image");
    assert_eq!(still.attachments.len(), 1);
}

/// The allowed calls are the positive control. The six legacy attach names are never sent.
#[tokio::test]
async fn never_calls_legacy_attach_methods() {
    let (gateway, client, _inbound) = MockGateway::start().await;
    tokio::time::pause();
    let log = Arc::new(Mutex::new(Vec::new()));
    let attachment = service(client.clone(), &log, PathBuf::from("/srv/talaria-home"));
    let session = session();
    let directory = tempfile::tempdir().expect("project");
    let notes = directory.path().join("notes.txt");
    std::fs::write(&notes, b"notes").expect("notes");
    gateway.push_result(serde_json::to_value(CompletionItemsResult { items: Vec::new() }).unwrap());
    gateway.push_result(file_result("notes.txt", false, "@file:notes.txt"));
    gateway.push_result(image_result("image/png"));
    gateway.push_result(json!({"status": "queued"}));

    attachment.execute(AttachmentEffect::Complete {
        session: session.clone(),
        request: CompletionRequest {
            word: "@calc".to_string(),
            generation: 1,
        },
    });
    settle_until(|| log.lock().expect("event log").len() == 1).await;
    attachment.execute(AttachmentEffect::AttachFile {
        session: session.clone(),
        path: notes,
        remainder: String::new(),
    });
    settle_until(|| log.lock().expect("event log").len() == 2).await;
    attachment.execute(AttachmentEffect::AttachImage {
        session: session.clone(),
        chip: ChipId(1),
        bytes: png_bytes(),
        ext: "png",
    });
    settle_until(|| log.lock().expect("event log").len() == 3).await;
    let sessions = SessionService::with_client("launch", client);
    let _ = sessions
        .execute(Effect::SendPrompt {
            session_id: session,
            text: "[Image #1] What colour is this image? One word.".to_string(),
            submission_id: "sub-1".to_string(),
            attachments: vec![Attachment {
                path: "<tmp>/cache/red.png".to_string(),
                mime: "image/png".to_string(),
            }],
        })
        .await;
    settle().await;

    let seen: Vec<String> = gateway
        .seen()
        .into_iter()
        .filter_map(|frame| frame.method)
        .collect();
    for name in [
        complete_path::NAME,
        file_attach::NAME,
        canonical::image_attach_bytes::NAME,
        prompt_submit::NAME,
    ] {
        assert!(seen.iter().any(|method| method == name), "missing {name}");
    }
    for name in [
        clipboard_paste::NAME,
        image_attach::NAME,
        image_detach::NAME,
        input_detect_drop::NAME,
        pdf_attach::NAME,
        paste_collapse::NAME,
    ] {
        assert!(seen.iter().all(|method| method != name), "saw {name}");
    }
}

const CREDENTIAL_NOTICE: &str = "Talaria does not attach credential files.";

#[tokio::test]
async fn only_uploaded_file_chips_can_submit_hermes_storage_references() {
    // Give the mock gateway a private home without changing other tests' environment.
    if std::env::var_os("TALARIA_TEST_UPLOAD_HOME").is_none() {
        let home = tempfile::tempdir().unwrap();
        plant(&home.path().join("config.toml"));
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "attachments_service::only_uploaded_file_chips_can_submit_hermes_storage_references"])
            .env("HERMES_HOME", home.path())
            .env("TALARIA_TEST_UPLOAD_HOME", "1")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&result.stdout);
        assert!(
            result.status.success() && stdout.contains("1 passed"),
            "{stdout}"
        );
        return;
    }
    let home = hermes_client::default_home();
    let config = home.join("config.toml");
    let stored = home.join("profiles/fixture/attachments/notes.txt");
    let reference = format!("@file:{}", stored.display());
    let (gateway, client, _inbound) = MockGateway::start().await;
    tokio::time::pause();
    let project = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let log = Arc::new(Mutex::new(Vec::new()));
    let service = service(client, &log, project.path().to_owned());
    let session = session();
    let refused = dropped(&service, &log, &session, project.path(), config.clone()).await;
    assert_credential(&refused, "Hermes configuration");
    assert!(gateway.requests(file_attach::NAME).is_empty());

    let mut state = AttachmentsState::new(CollapseRule::HERMES_DEFAULT, 1024 * 1024);
    let notes = outside.path().join("notes.txt");
    std::fs::write(&notes, "example notes").unwrap();
    let drop = dropped(&service, &log, &session, project.path(), notes).await;
    let mut effects = state.on_event(drop, &session, "", 0);
    assert_eq!(effects.len(), 1);
    gateway.push_result(file_result("notes.txt", true, &reference));
    log.lock().unwrap().clear();
    service.execute(effects.remove(0));
    settle_until(|| !log.lock().unwrap().is_empty()).await;
    assert_eq!(gateway.requests(file_attach::NAME).len(), 1);
    let event = log.lock().unwrap().remove(0);
    let edit = state.on_event(event, &session, "", 0);
    let [AttachmentEffect::EditDraft { text: label, .. }] = edit.as_slice() else {
        panic!("the uploaded file must insert a chip");
    };
    assert_eq!(label, "[File #1: notes.txt]");
    for raw in [&reference, &format!("@file:{}", config.display())] {
        let paste = state.chips.collapse_paste(raw);
        for untrusted in [raw, &paste] {
            for draft in [untrusted.clone(), format!("{label} {untrusted}")] {
                assert_eq!(state.on_submit(&draft).unwrap_err(), CREDENTIAL_NOTICE);
            }
        }
    }
    let expanded = state.on_submit(&format!("{label} summarize")).unwrap();
    assert_eq!(expanded.text, format!("{reference} summarize"));
}

fn plant(path: &Path) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("parent");
    }
    std::fs::write(path, b"secret").expect("file");
}

async fn dropped(
    attachment: &AttachmentService,
    log: &Arc<Mutex<Vec<AttachmentEvent>>>,
    session: &SessionId,
    folder: &Path,
    path: PathBuf,
) -> AttachmentEvent {
    log.lock().expect("event log").clear();
    attachment.execute(AttachmentEffect::ResolveDrop {
        session: session.clone(),
        folder: folder.to_path_buf(),
        candidates: vec![DropCandidate {
            path,
            remainder: String::new(),
        }],
        original: "dropped".to_string(),
    });
    settle_until(|| !log.lock().expect("event log").is_empty()).await;
    log.lock()
        .expect("event log")
        .first()
        .expect("drop event")
        .clone()
}

fn assert_credential(event: &AttachmentEvent, label: &str) {
    match event {
        AttachmentEvent::DropRefused { notice, .. } => {
            assert_eq!(notice, CREDENTIAL_NOTICE, "{label}");
        }
        other => panic!("{label} was not refused: {other:?}"),
    }
}

fn assert_attached(event: &AttachmentEvent, path: &Path) {
    match event {
        AttachmentEvent::DropFile { path: dropped, .. } => assert_eq!(dropped, path),
        other => panic!("{} was refused: {other:?}", path.display()),
    }
}

/// Stores, private-key names, and env files are refused. Ordinary neighbours attach.
#[tokio::test]
async fn credential_denylist_matches_stores_keys_and_env_names() {
    let (_gateway, client, _inbound) = MockGateway::start().await;
    tokio::time::pause();
    let home_dir = tempfile::tempdir().expect("home");
    let project = tempfile::tempdir().expect("project");
    let log = Arc::new(Mutex::new(Vec::new()));
    let attachment = service(client, &log, home_dir.path().to_path_buf());
    let session = session();
    let home = home_dir.path();
    let folder = project.path();

    let denied = [
        home.join("Library/Keychains/login.keychain-db"),
        home.join("Library/Keychains/foo/bar/login.keychain"),
        home.join(".password-store/foo.gpg"),
        home.join(".password-store/sub/dir/secret.gpg"),
        home.join(".config/op/config"),
        home.join(".config/op/accounts/personal/config"),
        home.join(".config/1password/config"),
        home.join(".config/1password/profiles/nested/secret"),
        home.join(".local/share/keyrings/login.keyring"),
        home.join(".local/share/keyrings/nested/default.keyring"),
        home.join(".git-credentials"),
        home.join(".config/git/credentials"),
        home.join(".config/age/keys.txt"),
        home.join(".config/age/nested/keys.txt"),
        home.join(".config/sops/age/keys.txt"),
        home.join(".config/sops/nested/age/keys.txt"),
        home.join("library/keychains/login.keychain-db"),
        home.join(".Password-Store/secret.gpg"),
        home.join(".Config/OP/config"),
        home.join(".Config/1Password/profiles/nested/secret"),
        home.join(".Local/Share/Keyrings/login.keyring"),
        home.join(".CONFIG/age/keys.txt"),
        home.join(".Config/Sops/age/keys.txt"),
        home.join(".Config/Git/Credentials"),
        home.join(".GIT-CREDENTIALS"),
        folder.join(".env.prod.local"),
        folder.join("server.pem"),
        folder.join("tls.key"),
        folder.join("cert.p12"),
        folder.join("cert.pfx"),
        folder.join("Server.PEM"),
        folder.join("TLS.KEY"),
        folder.join("Cert.P12"),
        folder.join("Archive.PFX"),
        folder.join("id_rsa"),
        folder.join("id_ed25519"),
        folder.join("id_ecdsa"),
        folder.join("id_dsa"),
        folder.join("ID_ED25519"),
    ];
    for path in &denied {
        plant(path);
    }
    let notes = folder.join("notes.txt");
    let source = folder.join("main.rs");
    let public_key = folder.join("id_ed25519.pub");
    let near_env = folder.join("readme.env.txt");
    plant(&notes);
    plant(&source);
    plant(&public_key);
    plant(&near_env);

    for path in &denied {
        let event = dropped(&attachment, &log, &session, folder, path.clone()).await;
        assert_credential(&event, &path.display().to_string());
    }

    let mut env_names = Vec::new();
    for stem in [
        "prod",
        "staging",
        "foo",
        "development",
        "test",
        "ci",
        "preview",
        "example",
    ] {
        for tail in ["", ".local"] {
            let name = format!(".env.{stem}{tail}");
            env_names.push(name.to_ascii_uppercase());
            env_names.push(name);
        }
    }
    env_names.extend([
        ".ENV.PROD".to_owned(),
        ".Env.Local".to_owned(),
        ".ENV".to_owned(),
        ".ENVRC".to_owned(),
    ]);
    for name in &env_names {
        let folded = name.to_ascii_lowercase();
        assert!(
            folded == ".env" || folded == ".envrc" || folded.starts_with(".env."),
            "{name} is outside the env-file property"
        );
        let path = folder.join(name);
        plant(&path);
        let event = dropped(&attachment, &log, &session, folder, path.clone()).await;
        assert_credential(&event, name);
    }

    for path in [&notes, &source, &public_key, &near_env] {
        let event = dropped(&attachment, &log, &session, folder, path.clone()).await;
        assert_attached(&event, path);
    }

    let named = folder.join("via-name.pem");
    symlink(&notes, &named).expect("name symlink");
    assert_credential(
        &dropped(&attachment, &log, &session, folder, named).await,
        "private-key symlink name",
    );
    let targeted = folder.join("via-target.txt");
    symlink(home.join(".password-store/foo.gpg"), &targeted).expect("target symlink");
    assert_credential(
        &dropped(&attachment, &log, &session, folder, targeted).await,
        "symlink into a credential store",
    );
    let linked_store = folder.join("linked-store");
    symlink(home.join(".password-store"), &linked_store).expect("store symlink");
    let linked_file = linked_store.join("foo.gpg");
    assert_credential(
        &dropped(&attachment, &log, &session, folder, linked_file).await,
        "file reached through a store symlink",
    );
    let ordinary = folder.join("ok.txt");
    symlink(&notes, &ordinary).expect("ordinary symlink");
    assert_attached(
        &dropped(&attachment, &log, &session, folder, ordinary.clone()).await,
        &ordinary,
    );

    std::fs::remove_file(home.join(".config/git/credentials")).expect("remove credentials file");
    let _ = std::fs::remove_file(home.join(".Config/Git/Credentials"));
    let nested_git = home.join(".config/git/credentials/nested/token");
    plant(&nested_git);
    assert_credential(
        &dropped(&attachment, &log, &session, folder, nested_git).await,
        "nested git credentials",
    );
    let nested_alias = home.join(".Config/Git/Credentials/nested/token");
    plant(&nested_alias);
    assert_credential(
        &dropped(&attachment, &log, &session, folder, nested_alias).await,
        "nested git credentials, alternate case",
    );

    let outside = tempfile::tempdir().expect("outside store");
    let link_home_dir = tempfile::tempdir().expect("link home");
    let outside_key = outside.path().join("keys.txt");
    plant(&outside_key);
    std::fs::create_dir(link_home_dir.path().join(".config")).expect("config dir");
    symlink(outside.path(), link_home_dir.path().join(".config/age")).expect("age symlink");
    let link_log = Arc::new(Mutex::new(Vec::new()));
    let (_gateway, link_client, _inbound) = MockGateway::start().await;
    let link_attachment = service(link_client, &link_log, link_home_dir.path().to_path_buf());
    let through = link_home_dir.path().join(".config/age/keys.txt");
    assert_credential(
        &dropped(&link_attachment, &link_log, &session, folder, through).await,
        "symlink store path",
    );
    assert_credential(
        &dropped(&link_attachment, &link_log, &session, folder, outside_key).await,
        "canonical target of a symlinked store",
    );

    // APFS refuses file names that are not valid UTF-8.
    #[cfg(not(target_os = "macos"))]
    {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;

        let mut env_bytes = b".env.prod".to_vec();
        env_bytes.push(0xff);
        let raw_env = folder.join(OsString::from_vec(env_bytes));
        plant(&raw_env);
        assert_credential(
            &dropped(&attachment, &log, &session, folder, raw_env.clone()).await,
            "non-utf8 dotenv name",
        );
        let mut key_bytes = b"key".to_vec();
        key_bytes.push(0xff);
        key_bytes.extend_from_slice(b".pem");
        let raw_key = folder.join(OsString::from_vec(key_bytes));
        plant(&raw_key);
        assert_credential(
            &dropped(&attachment, &log, &session, folder, raw_key).await,
            "non-utf8 private-key suffix",
        );
        let alias = folder.join("utf8-alias.txt");
        symlink(&raw_env, &alias).expect("utf8 alias");
        assert_credential(
            &dropped(&attachment, &log, &session, folder, alias).await,
            "utf8 symlink to a non-utf8 credential",
        );
    }
}

/// Hermes reparses `file.attach` paths, so a local name that would change meaning is refused.
#[tokio::test]
async fn file_attach_refuses_hermes_reinterpreted_paths() {
    let (gateway, client, _inbound) = MockGateway::start().await;
    tokio::time::pause();
    let home_dir = tempfile::tempdir().expect("home");
    let project = tempfile::tempdir().expect("project");
    let log = Arc::new(Mutex::new(Vec::new()));
    let attachment = service(client, &log, home_dir.path().to_path_buf());
    let session = session();
    let folder = project.path();
    let notes = folder.join("notes.txt");
    plant(&notes);
    let spaced = folder.join("report.txt ");
    plant(&spaced);
    let dollar = folder.join("note$HOME.txt");
    plant(&dollar);
    let braced = folder.join("note${HOME}.txt");
    plant(&braced);
    let tilde = folder.join("~id_ed25519");
    plant(&tilde);
    let nested_tilde = folder.join("~").join("id_ed25519");
    plant(&nested_tilde);

    for path in [&spaced, &dollar, &braced, &tilde, &nested_tilde] {
        log.lock().expect("event log").clear();
        attachment.execute(AttachmentEffect::AttachFile {
            session: session.clone(),
            path: path.clone(),
            remainder: String::new(),
        });
        settle_until(|| !log.lock().expect("event log").is_empty()).await;
        match log.lock().expect("event log").as_slice() {
            [AttachmentEvent::AttachFailed { notice, .. }] => {
                assert_eq!(notice, CREDENTIAL_NOTICE, "{}", path.display());
            }
            other => panic!("{} was sent to Hermes: {other:?}", path.display()),
        }
    }
    assert!(gateway.requests(file_attach::NAME).is_empty());

    gateway.push_result(file_result("notes.txt", false, "@file:notes.txt"));
    log.lock().expect("event log").clear();
    attachment.execute(AttachmentEffect::AttachFile {
        session,
        path: notes,
        remainder: String::new(),
    });
    settle_until(|| !log.lock().expect("event log").is_empty()).await;
    let calls = gateway.requests(file_attach::NAME);
    assert_eq!(calls.len(), 1);
    let canonical = std::fs::canonicalize(folder.join("notes.txt")).expect("canonical");
    assert_eq!(
        calls[0].params["path"],
        canonical.to_str().expect("canonical path")
    );
}

mod remote_mentions {
    use super::*;
    use std::time::Instant;
    use talaria_app::app::{AppEffect, AppMessage, AppState, UserAction, update};
    use talaria_app::attachments::Action;
    use talaria_app::sessions::OpenedSession;

    fn opened(home: &Path, workspace: &Path, remote: bool) -> AppState {
        let mut snapshot: hermes_contract::schemas::CanonicalSnapshot =
            serde_json::from_str(include_str!("../data/running_turn.json")).unwrap();
        snapshot.info.cwd = Some(workspace.to_string_lossy().into_owned());
        snapshot.running = false;
        let mut state = AppState::new("reference-check");
        if remote {
            state.attached_to_remote_gateway();
        }
        state.attachments.set_home(home.to_owned());
        update(
            &mut state,
            AppMessage::Opened {
                opened: OpenedSession::from_snapshot(snapshot),
                notice: None,
            },
        );
        state
    }

    /// Without a session a tick has nothing to do, so no deadline may stay in the past.
    #[test]
    fn a_clipboard_read_that_outlives_its_session_leaves_no_deadline() {
        let folder = tempfile::tempdir().expect("a folder");
        let mut state = opened(folder.path(), folder.path(), false);
        let now = Instant::now();
        update(
            &mut state,
            AppMessage::User(UserAction::AttachmentKey {
                action: Action::AttachClipboardImage,
                text: String::new(),
                caret: 0,
                now,
            }),
        );
        let due = now + Duration::from_millis(150);
        assert_eq!(state.attachments.next_deadline(), Some(due));
        state.opened = None;
        update(&mut state, AppMessage::AttachmentTick(due));
        assert_eq!(state.attachments.next_deadline(), None);
    }

    fn start_query(state: &mut AppState, query: &str) -> AttachmentEffect {
        let now = Instant::now();
        update(
            state,
            AppMessage::User(UserAction::DraftEdited {
                text: query.to_owned(),
                caret: query.len(),
                typed: true,
                recalled: false,
                now,
            }),
        );
        update(
            state,
            AppMessage::AttachmentTick(now + Duration::from_millis(100)),
        )
        .into_iter()
        .find_map(|effect| match effect {
            AppEffect::Attachment(complete @ AttachmentEffect::Complete { .. }) => Some(complete),
            _ => None,
        })
        .expect("typing @ must request gateway completion")
    }

    fn accept(state: &mut AppState, query: &str) -> Vec<AppEffect> {
        update(
            state,
            AppMessage::User(UserAction::AttachmentKey {
                action: Action::CompletionAccept,
                text: query.to_string(),
                caret: query.len(),
                now: Instant::now(),
            }),
        )
    }

    fn has_refusal(effects: &[AppEffect]) -> bool {
        effects.iter().any(|effect| {
            matches!(effect, AppEffect::CommitLines(lines)
            if lines.iter().any(|line| line.contains("credential")))
        })
    }

    #[tokio::test]
    async fn remote_gateway_completes_and_inserts_a_path_only_present_on_its_profile() {
        let home = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        let mut state = opened(home.path(), project.path(), true);
        let (gateway, client, _inbound) = MockGateway::start().await;
        client.set_param_injector(Some(hermes_client::remote::profile_injector(
            "research".into(),
        )));
        let log = Arc::new(Mutex::new(Vec::new()));
        let attachment = service(client, &log, home.path().to_owned());
        let path = "remote-only/notes.md";
        let reference = format!("@file:{path}");
        assert!(!project.path().join(path).exists());
        gateway.push_result(json!({"items":[{"text":reference,"display":path,"meta":""}]}));
        attachment.execute(start_query(&mut state, "@remote"));
        settle_until(|| !log.lock().unwrap().is_empty()).await;
        let reply = log.lock().unwrap().pop().unwrap();
        update(&mut state, AppMessage::Attachment(reply));
        let accepted = accept(&mut state, "@remote");
        assert!(accepted.iter().any(|e| matches!(e,
            AppEffect::Attachment(AttachmentEffect::EditDraft { text, .. }) if text.trim_end() == reference)));
        let sent = update(
            &mut state,
            AppMessage::User(UserAction::Submit(reference.clone())),
        );
        assert!(sent.iter().any(
            |e| matches!(e, AppEffect::Send(Effect::SendPrompt { text, attachments, .. })
            if text == &reference && attachments.is_empty())
        ));
        let requests = gateway.seen();
        assert_eq!(requests.len(), 1, "completion must not upload a local file");
        assert_eq!(requests[0].method.as_deref(), Some(complete_path::NAME));
        assert_eq!(
            requests[0].params,
            json!({"session_id":session().as_str(),"word":"@remote","profile":"research"})
        );
    }

    fn answer_query(state: &mut AppState, name: &str) -> Vec<AppEffect> {
        let query = format!("@{name}");
        let AttachmentEffect::Complete { session, request } = start_query(state, &query) else {
            unreachable!()
        };
        update(
            state,
            AppMessage::Attachment(AttachmentEvent::Completions {
                session,
                generation: request.generation,
                items: vec![CompletionItem {
                    text: format!("@file:{name}"),
                    display: name.into(),
                    meta: String::new(),
                    kind: None,
                }],
            }),
        );
        accept(state, &query)
    }

    #[test]
    fn remote_gateway_keeps_lexical_credential_checks_on_accept_and_submit() {
        let home = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        let mut state = opened(home.path(), project.path(), true);
        for name in [
            ".env",
            ".envrc",
            ".ENV.test",
            "id_rsa",
            "id_ed25519",
            "id_ecdsa",
            "id_dsa",
            "keys/signing.pem",
            "tls.KEY",
            "cert.p12",
            "identity.pfx",
            "~/.hermes/.env",
            "~/.ssh/config",
            "~/.aws/config",
            "~/.gnupg/private",
            "~/.kube/config",
            "~/.docker/config.json",
            "~/.azure/identity",
            "~/.config/gh/hosts.yml",
            "~/.config/gcloud/account",
            "~/.talaria/remotes.toml",
            "~/Library/Keychains/login",
            "~/.password-store/account",
            "~/.config/op/account",
            "~/.config/1password/config",
            "~/.local/share/keyrings/login",
            "~/.config/age/keys.txt",
            "~/.config/sops/keys",
            "~/.config/git/credentials",
            "~/.bashrc",
            "~/.zshrc",
            "~/.profile",
            "~/.bash_profile",
            "~/.zprofile",
            "~/.netrc",
            "~/.pgpass",
            "~/.npmrc",
            "~/.pypirc",
            "~/.git-credentials",
        ] {
            let accepted = answer_query(&mut state, name);
            assert!(has_refusal(&accepted), "completion accepted {name}");
            assert!(
                !accepted.iter().any(|e| matches!(
                    e,
                    AppEffect::Attachment(AttachmentEffect::EditDraft { .. })
                ))
            );
            let effects = update(
                &mut state,
                AppMessage::User(UserAction::Submit(format!("read @file:{name}"))),
            );
            assert!(has_refusal(&effects), "submission accepted {name}");
            assert!(
                !effects
                    .iter()
                    .any(|e| matches!(e, AppEffect::Send(_) | AppEffect::Attachment(_)))
            );
        }
    }

    #[test]
    fn only_local_mentions_follow_client_symlinks_on_accept_and_submit() {
        let home = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        let target = project.path().join(".env");
        std::fs::write(&target, b"synthetic test fixture").unwrap();
        symlink(target, project.path().join("notes.md")).unwrap();
        // The local credential store itself can also be a symlink. Its local
        // destination must not redefine which remote directories are private.
        let ordinary_dir = project.path().join("shared");
        std::fs::create_dir(&ordinary_dir).unwrap();
        symlink(&ordinary_dir, home.path().join(".ssh")).unwrap();

        assert_only_local_refusal(
            home.path(),
            project.path(),
            &["notes.md", "shared/readme.md"],
        );
    }

    #[test]
    fn missing_mentions_under_a_symlinked_parent_resolve_the_local_store() {
        let root = tempfile::tempdir().unwrap();
        let var = root.path().join("var");
        let private_var = root.path().join("private/var");
        std::fs::create_dir_all(&private_var).unwrap();
        symlink(&private_var, &var).unwrap();
        let home = var.join("home");
        let project = var.join("project");
        std::fs::create_dir(&home).unwrap();
        std::fs::create_dir_all(project.join("shared")).unwrap();
        symlink(project.join("shared"), home.join(".ssh")).unwrap();

        assert_only_local_refusal(
            &home,
            &project,
            &["shared/readme.md", "shared/missing/readme.md"],
        );
    }

    fn assert_only_local_refusal(home: &Path, project: &Path, names: &[&str]) {
        for remote in [false, true] {
            let mut state = opened(home, project, remote);
            for &name in names {
                let accepted = answer_query(&mut state, name);
                assert_eq!(
                    has_refusal(&accepted),
                    !remote,
                    "completion {name}, remote={remote}"
                );
                let reference = format!("@file:{name}");
                assert_eq!(accepted.iter().any(|e| matches!(e, AppEffect::Attachment(AttachmentEffect::EditDraft { text, .. })
                    if text.trim_end() == reference)), remote);
                let effects = update(
                    &mut state,
                    AppMessage::User(UserAction::Submit(reference.clone())),
                );
                assert_eq!(
                    has_refusal(&effects),
                    !remote,
                    "submission {name}, remote={remote}"
                );
                assert_eq!(effects.iter().any(|e| matches!(e, AppEffect::Send(Effect::SendPrompt { text, .. }) if text == &reference)), remote);
            }
        }
    }

    #[test]
    fn remote_startup_init_sequence_preserves_remote_gateway_mode_and_skips_local_canonicalize() {
        let home = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        let target = project.path().join(".env");
        std::fs::write(&target, b"synthetic test fixture").unwrap();
        symlink(&target, project.path().join("notes.md")).unwrap();

        // Reproduce `run_inner` startup order: mark remote gateway BEFORE initializing attachments.
        let mut state = AppState::new("remote-startup-init");
        state.attached_to_remote_gateway();
        talaria_app::app::configure_run_attachments(
            &mut state,
            CollapseRule::HERMES_DEFAULT,
            project.path().to_path_buf(),
            home.path().to_path_buf(),
        );
        let mut snapshot: hermes_contract::schemas::CanonicalSnapshot =
            serde_json::from_str(include_str!("../data/open_approval.json")).unwrap();
        snapshot.session_id = session().as_str().to_string();
        snapshot.info.cwd = Some(project.path().display().to_string());
        update(
            &mut state,
            AppMessage::Opened {
                opened: OpenedSession::from_snapshot(snapshot),
                notice: None,
            },
        );

        let accepted = answer_query(&mut state, "notes.md");
        assert!(
            !has_refusal(&accepted),
            "remote startup must keep remote mode after configure_run_attachments: {accepted:?}"
        );
        let effects = update(
            &mut state,
            AppMessage::User(UserAction::Submit("@file:notes.md".into())),
        );
        assert!(
            !has_refusal(&effects),
            "remote submission must not canonicalize local symlink after startup: {effects:?}"
        );
        assert!(effects.iter().any(|e| matches!(
            e,
            AppEffect::Send(Effect::SendPrompt { text, .. }) if text == "@file:notes.md"
        )));
    }

    #[test]
    fn remote_gateway_blocks_gateway_namespace_and_relative_home_credentials() {
        let client_home = PathBuf::from("/Users/local-client");
        for gateway_workspace in [
            PathBuf::from("/home/gateway-user/workspace/project"),
            PathBuf::from("."),
        ] {
            let mut state = opened(&client_home, &gateway_workspace, true);
            for denied in [
                "../.aws/credentials",
                "../../.aws/config",
                ".aws/credentials",
                "../.ssh/config",
                ".ssh/authorized_keys",
                "../.hermes/config.yaml",
                ".hermes/auth.json",
                "../.config/gh/hosts.yml",
                "../../.netrc",
                "/home/gateway-user/.aws/credentials",
                "/home/other/.kube/config",
                "/Users/bob/.config/gcloud/credentials.db",
                "/root/.netrc",
                "~deploy/.docker/config.json",
            ] {
                let accepted = answer_query(&mut state, denied);
                assert!(
                    has_refusal(&accepted),
                    "remote completion accepted {denied} in workspace {}",
                    gateway_workspace.display()
                );
                let effects = update(
                    &mut state,
                    AppMessage::User(UserAction::Submit(format!("inspect @file:{denied}"))),
                );
                assert!(
                    has_refusal(&effects),
                    "remote submission accepted {denied} in workspace {}",
                    gateway_workspace.display()
                );
                assert!(
                    !effects
                        .iter()
                        .any(|e| matches!(e, AppEffect::Send(_) | AppEffect::Attachment(_)))
                );
            }

            // `@folder:` completions/references into credential stores are also refused.
            for folder in ["@folder:.aws/", "@folder:../.ssh/", "@folder:~/.hermes/"] {
                let effects = update(
                    &mut state,
                    AppMessage::User(UserAction::Submit(format!("inspect {folder}"))),
                );
                assert!(
                    has_refusal(&effects),
                    "remote submission accepted {folder} in workspace {}",
                    gateway_workspace.display()
                );
            }

            // Ordinary remote workspace paths still pass.
            for allowed in ["remote-only/notes.md", "src/main.rs", "../shared/README.md"] {
                let accepted = answer_query(&mut state, allowed);
                assert!(
                    !has_refusal(&accepted),
                    "remote completion falsely refused {allowed} in workspace {}",
                    gateway_workspace.display()
                );
                let effects = update(
                    &mut state,
                    AppMessage::User(UserAction::Submit(format!("read @file:{allowed}"))),
                );
                assert!(
                    !has_refusal(&effects),
                    "remote submission falsely refused {allowed} in workspace {}",
                    gateway_workspace.display()
                );
                assert!(effects.iter().any(|e| matches!(
                    e,
                    AppEffect::Send(Effect::SendPrompt { text, .. })
                        if text == &format!("read @file:{allowed}")
                )));
            }
        }
    }

    #[test]
    fn remote_gateway_blocks_custom_service_account_home_credentials() {
        let client_home = PathBuf::from("/Users/local-client");
        let gateway_workspace = PathBuf::from("/srv/hermes/workspace/project");
        let mut state = opened(&client_home, &gateway_workspace, true);
        for denied in [
            "/srv/hermes/.aws/credentials",
            "/var/lib/svc/.ssh/id_ed25519",
            "/var/lib/svc/.ssh/config",
            "/srv/hermes/.gnupg/private-keys-v1.d/key",
            "/srv/hermes/.hermes/config.yaml",
            "/var/lib/svc/.config/gcloud/credentials.db",
            "/opt/svc/.kube/config",
            "/srv/hermes/.netrc",
            "/srv/hermes/.pgpass",
            "/srv/hermes/.docker/config.json",
            "/srv/hermes/.talaria/remotes.toml",
            "/srv/hermes/Library/Keychains/login.keychain",
            "../svc/.aws/credentials",
        ] {
            let accepted = answer_query(&mut state, denied);
            assert!(
                has_refusal(&accepted),
                "remote completion accepted custom-home credential {denied}"
            );
            let effects = update(
                &mut state,
                AppMessage::User(UserAction::Submit(format!("inspect @file:{denied}"))),
            );
            assert!(
                has_refusal(&effects),
                "remote submission accepted custom-home credential {denied}"
            );
            assert!(
                !effects
                    .iter()
                    .any(|e| matches!(e, AppEffect::Send(_) | AppEffect::Attachment(_)))
            );
        }

        for folder in [
            "@folder:/srv/hermes/.aws/",
            "@folder:/var/lib/svc/.ssh/",
            "@folder:/srv/hermes/.hermes/",
        ] {
            let effects = update(
                &mut state,
                AppMessage::User(UserAction::Submit(format!("inspect {folder}"))),
            );
            assert!(
                has_refusal(&effects),
                "remote submission accepted custom-home credential folder {folder}"
            );
        }

        // Known custom gateway Hermes home (not named `.hermes`) is also blocked when reported
        // via `runtime.describe.profile_id`.
        state
            .attachments
            .set_gateway_profile_id("/srv/custom-hermes/profiles/default");
        let custom_secret = "/srv/custom-hermes/auth.json";
        assert!(
            has_refusal(&answer_query(&mut state, custom_secret)),
            "remote completion accepted known gateway Hermes home file {custom_secret}"
        );
        let effects = update(
            &mut state,
            AppMessage::User(UserAction::Submit(format!("inspect @file:{custom_secret}"))),
        );
        assert!(
            has_refusal(&effects),
            "remote submission accepted known gateway Hermes home file {custom_secret}"
        );

        // Ordinary files under `/srv` or `/var/lib` remain allowed.
        for allowed in [
            "/srv/hermes/workspace/notes.md",
            "/var/lib/svc/app/src/main.rs",
        ] {
            assert!(
                !has_refusal(&answer_query(&mut state, allowed)),
                "remote completion falsely refused {allowed}"
            );
            let effects = update(
                &mut state,
                AppMessage::User(UserAction::Submit(format!("read @file:{allowed}"))),
            );
            assert!(
                !has_refusal(&effects),
                "remote submission falsely refused {allowed}"
            );
            assert!(effects.iter().any(|e| matches!(
                e,
                AppEffect::Send(Effect::SendPrompt { text, .. })
                    if text == &format!("read @file:{allowed}")
            )));
        }
    }

    #[test]
    fn folder_reference_lexical_filter_is_scoped_to_remote_gateways() {
        let home = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();

        let mut local = opened(home.path(), project.path(), false);
        let local_effects = update(
            &mut local,
            AppMessage::User(UserAction::Submit("inspect @folder:~/.aws/".into())),
        );
        assert!(
            !has_refusal(&local_effects),
            "local gateway must keep pre-existing @folder: behavior: {local_effects:?}"
        );
        assert!(local_effects.iter().any(|e| matches!(
            e,
            AppEffect::Send(Effect::SendPrompt { text, .. }) if text == "inspect @folder:~/.aws/"
        )));

        let mut remote = opened(home.path(), project.path(), true);
        let remote_effects = update(
            &mut remote,
            AppMessage::User(UserAction::Submit("inspect @folder:~/.aws/".into())),
        );
        assert!(
            has_refusal(&remote_effects),
            "remote gateway must refuse credential @folder: references: {remote_effects:?}"
        );
        assert!(
            !remote_effects
                .iter()
                .any(|e| matches!(e, AppEffect::Send(_)))
        );
    }

    #[test]
    fn remote_gateway_refuses_references_into_an_advertised_primary_home_with_a_custom_name() {
        let client_home = PathBuf::from("/Users/local-client");
        let gateway_workspace = PathBuf::from("/srv/workspace/project");
        let mut state = opened(&client_home, &gateway_workspace, true);
        state
            .attachments
            .set_gateway_profile_id("/srv/my-hermes-primary");

        for denied in [
            "/srv/my-hermes-primary/config.yaml",
            "/srv/my-hermes-primary/auth.json",
            "/srv/my-hermes-primary/sub/../notes.txt",
            "../../my-hermes-primary/auth.json",
            "../../my-hermes-primary/config.yaml",
        ] {
            let accepted = answer_query(&mut state, denied);
            assert!(
                has_refusal(&accepted),
                "remote completion accepted custom primary home file {denied}"
            );
            let effects = update(
                &mut state,
                AppMessage::User(UserAction::Submit(format!("inspect @file:{denied}"))),
            );
            assert!(
                has_refusal(&effects),
                "remote submission accepted custom primary home file {denied}"
            );
            assert!(
                !effects
                    .iter()
                    .any(|e| matches!(e, AppEffect::Send(_) | AppEffect::Attachment(_)))
            );
        }

        for folder in [
            "@folder:/srv/my-hermes-primary/",
            "@folder:../../my-hermes-primary/",
        ] {
            let effects = update(
                &mut state,
                AppMessage::User(UserAction::Submit(format!("inspect {folder}"))),
            );
            assert!(
                has_refusal(&effects),
                "remote submission accepted custom primary home folder {folder}"
            );
            assert!(
                !effects
                    .iter()
                    .any(|e| matches!(e, AppEffect::Send(_) | AppEffect::Attachment(_)))
            );
        }

        // Sibling directory sharing a prefix and workspace files remain allowed.
        for allowed in ["/srv/my-hermes-primary-other/notes.md", "src/lib.rs"] {
            assert!(
                !has_refusal(&answer_query(&mut state, allowed)),
                "remote completion falsely refused {allowed}"
            );
            let effects = update(
                &mut state,
                AppMessage::User(UserAction::Submit(format!("read @file:{allowed}"))),
            );
            assert!(
                !has_refusal(&effects),
                "remote submission falsely refused {allowed}"
            );
            assert!(effects.iter().any(|e| matches!(
                e,
                AppEffect::Send(Effect::SendPrompt { text, .. })
                    if text == &format!("read @file:{allowed}")
            )));
        }
    }

    #[test]
    fn remote_single_component_home_blocks_completion_and_submit_but_not_siblings() {
        for (profile, path, blocked) in [
            ("/mount", "/mount/notes.md", true),
            ("/mount/profiles/work", "/mount/notes.md", true),
            (
                "/mount/profiles/work",
                "/mount/profiles/work/notes.md",
                true,
            ),
            ("/mount", "/mounts/notes.md", false),
            ("/", "/work/notes.md", false),
            ("/profiles/work", "/work/notes.md", false),
        ] {
            let mut state = opened(Path::new("/home/client"), Path::new("/work"), true);
            state.attachments.set_gateway_profile_id(profile);
            let completed = answer_query(&mut state, path);
            assert_eq!(has_refusal(&completed), blocked, "{profile} {path}");
            assert_eq!(
                completed.iter().any(|effect| matches!(
                    effect,
                    AppEffect::Attachment(AttachmentEffect::EditDraft { .. })
                )),
                !blocked
            );
            let sent = update(
                &mut state,
                AppMessage::User(UserAction::Submit(format!("@file:{path}"))),
            );
            assert_eq!(has_refusal(&sent), blocked, "{profile} {path}");
            assert_eq!(
                sent.iter()
                    .any(|effect| matches!(effect, AppEffect::Send(_))),
                !blocked
            );
        }
    }

    #[test]
    fn held_prompt_preserves_an_uploaded_reference_when_gateway_home_becomes_known() {
        let mut state = AppState::new("held-upload");
        state.attached_to_remote_gateway();
        let mut snapshot: hermes_contract::schemas::CanonicalSnapshot =
            serde_json::from_str(include_str!("../data/running_turn.json")).unwrap();
        snapshot.running = false;
        let session = SessionId::new(snapshot.session_id.clone());
        let reference = "@file:/srv/custom-primary/profiles/fixture/attachments/notes.txt";
        let edit = state.attachments.on_event(
            AttachmentEvent::FileAttached {
                session: session.clone(),
                name: "notes.txt".into(),
                ref_text: reference.into(),
                uploaded: true,
                remainder: String::new(),
            },
            &session,
            "",
            0,
        );
        let [AttachmentEffect::EditDraft { text: label, .. }] = edit.as_slice() else {
            panic!("missing file label");
        };
        let paste = state.attachments.chips.collapse_paste("summarize");
        let draft = format!("{paste} {label}");
        let held = update(&mut state, AppMessage::User(UserAction::Submit(draft)));
        assert!(!has_refusal(&held));
        assert!(!held.iter().any(|e| matches!(e, AppEffect::Send(_))));
        state
            .attachments
            .set_gateway_profile_id("/srv/custom-primary/profiles/fixture");
        let effects = update(
            &mut state,
            AppMessage::Opened {
                opened: OpenedSession::from_snapshot(snapshot),
                notice: None,
            },
        );
        assert!(!has_refusal(&effects));
        assert!(effects.iter().any(|e| matches!(e,
            AppEffect::Send(Effect::SendPrompt { text, .. }) if text == &format!("summarize {reference}")
        )));
    }

    #[test]
    fn held_remote_prompt_rechecks_text_and_expansion_and_returns_attachments() {
        use talaria_core::session::SessionId;

        for pasted in [false, true] {
            let mut state = AppState::new("held-reference");
            state.attached_to_remote_gateway();
            let mut snapshot: hermes_contract::schemas::CanonicalSnapshot =
                serde_json::from_str(include_str!("../data/running_turn.json")).unwrap();
            snapshot.info.cwd = Some("/srv/work".into());
            let (chip, image) = state
                .attachments
                .chips
                .begin_image("", &SessionId::new(snapshot.session_id.clone()))
                .unwrap();
            state
                .attachments
                .chips
                .image_ready(chip, "held-image".into(), "image/png".into());
            let reference = if pasted {
                state
                    .attachments
                    .chips
                    .collapse_paste("inspect @file:../custom-primary/notes.md")
            } else {
                "inspect @file:/srv/custom-primary/notes.md".into()
            };
            let draft = format!("{reference} {image}");
            let held = update(
                &mut state,
                AppMessage::User(UserAction::Submit(draft.clone())),
            );
            assert!(!has_refusal(&held));
            assert!(!held.iter().any(|e| matches!(e, AppEffect::Send(_))));
            state
                .attachments
                .set_gateway_profile_id("/srv/custom-primary");
            let effects = update(
                &mut state,
                AppMessage::Opened {
                    opened: OpenedSession::from_snapshot(snapshot),
                    notice: None,
                },
            );
            assert!(has_refusal(&effects), "{effects:?}");
            assert!(!effects.iter().any(|e| matches!(e, AppEffect::Send(_))));
            assert!(
                effects
                    .iter()
                    .any(|e| matches!(e, AppEffect::LoadDraft(text) if text == &draft))
            );
            assert_eq!(state.draft, draft);
            let restored = state.attachments.chips.expand(&draft).unwrap();
            assert!(restored.text.contains("custom-primary/notes.md"));
            assert_eq!(restored.attachments[0].path, "held-image");
        }
    }

    #[test]
    fn remote_named_profile_protects_profile_and_root() {
        let client_home = PathBuf::from("/Users/local-client");
        let gateway_workspace = PathBuf::from("/srv/workspace/project");
        let mut state = opened(&client_home, &gateway_workspace, true);
        state
            .attachments
            .set_gateway_profile_id("/srv/custom-hermes/profiles/work");

        for denied in [
            "/srv/custom-hermes/profiles/work/notes.txt",
            "/srv/custom-hermes/profiles/work/config.yaml",
            "/srv/custom-hermes/auth.json",
            "../../custom-hermes/profiles/work/state.db",
            "../../custom-hermes/config.yaml",
        ] {
            assert!(
                has_refusal(&answer_query(&mut state, denied)),
                "remote completion accepted named profile/root file {denied}"
            );
            let effects = update(
                &mut state,
                AppMessage::User(UserAction::Submit(format!("inspect @file:{denied}"))),
            );
            assert!(
                has_refusal(&effects),
                "remote submission accepted named profile/root file {denied}"
            );
            assert!(!effects.iter().any(|e| matches!(e, AppEffect::Send(_))));
        }

        assert!(!has_refusal(&answer_query(
            &mut state,
            "/srv/workspace/project/README.md"
        )));
    }

    #[test]
    fn profile_switch_install_refreshes_and_keeps_protected_homes() {
        use talaria_app::app::SwitchInstall;
        use talaria_app::switch::SwitchOutcome;

        let client_home = PathBuf::from("/Users/local-client");
        let gateway_workspace = PathBuf::from("/srv/workspace/project");
        let mut state = opened(&client_home, &gateway_workspace, true);
        state
            .attachments
            .set_gateway_profile_id("/srv/hermes-alpha");

        // Switch installs profile-beta with a newly advertised profile_id.
        let mut snap: hermes_contract::schemas::CanonicalSnapshot =
            serde_json::from_str(include_str!("../data/open_approval.json")).unwrap();
        snap.session_id = "beta-session".into();
        snap.info.cwd = Some(gateway_workspace.display().to_string());
        let _ = update(
            &mut state,
            AppMessage::Switched {
                outcome: SwitchOutcome::Switched {
                    notice: "Switched to beta.".into(),
                },
                install: Some(SwitchInstall {
                    opened: OpenedSession::from_snapshot(snap),
                    service: SessionService::new("switch-test"),
                    link: None,
                    profile_id: Some("/srv/hermes-beta/profiles/work".into()),
                }),
                reason: None,
            },
        );

        // Both the earlier alpha primary home AND the newly switched beta profile + root stay protected.
        for denied in [
            "/srv/hermes-alpha/auth.json",
            "/srv/hermes-alpha/config.yaml",
            "/srv/hermes-beta/auth.json",
            "/srv/hermes-beta/profiles/work/notes.txt",
        ] {
            assert!(
                has_refusal(&answer_query(&mut state, denied)),
                "completion after profile switch accepted {denied}"
            );
            let effects = update(
                &mut state,
                AppMessage::User(UserAction::Submit(format!("inspect @file:{denied}"))),
            );
            assert!(
                has_refusal(&effects),
                "submission after profile switch accepted {denied}"
            );
            assert!(!effects.iter().any(|e| matches!(e, AppEffect::Send(_))));
        }

        // Ordinary workspace file remains allowed.
        let allowed = update(
            &mut state,
            AppMessage::User(UserAction::Submit("read @file:src/main.rs".into())),
        );
        assert!(!has_refusal(&allowed));
        assert!(allowed.iter().any(|e| matches!(
            e,
            AppEffect::Send(Effect::SendPrompt { text, .. }) if text == "read @file:src/main.rs"
        )));
    }
}
