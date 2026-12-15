//! Tool view. Issue 221. Expected headlines are written out by hand.

use crate::{bake, events::ev, snapshot_json};

use serde_json::{Value, json};
use std::ops::Range;
use std::path::Path;
use talaria_core::session::tool_view::tool_receipt;
use talaria_core::session::{
    AskedQuestion, Cell, CellId, OutcomeView, SessionState, ToolCell, ToolProgress, ToolStatus,
    format_duration, format_progress, tool_view, update,
};

const TS: &str = "../../docs/handoff/2026-10-22-next-steps/reference-slices/typescript/tests/fixtures/live-two-turns.jsonl";

fn cell(name: &str, status: ToolStatus) -> ToolCell {
    ToolCell {
        id: CellId::new(1),
        tool_id: "call-1".to_string(),
        name: name.to_string(),
        context: None,
        args: None,
        labels: Vec::new(),
        status,
        progress: None,
        summary: None,
        result: None,
        diff: None,
        duration_s: None,
        folder: None,
        approval_origin: None,
    }
}

fn failed(result: &str) -> ToolCell {
    let mut tool = cell("terminal", ToolStatus::Failed);
    tool.result = Some(result.to_string());
    tool
}

#[test]
fn receipt_shortens_the_original_path_before_width_clipping_without_changing_replay() {
    let folder = format!("/home/test/{}repo", "deep/".repeat(25));
    let path = format!("{folder}/src/notes.txt");
    let mut read = cell("read_file", ToolStatus::Succeeded);
    read.args = Some(json!({"path": path}));
    let original = tool_view(&read).subject;
    read.folder = Some(folder);
    let receipt = tool_receipt(&read, Some(Path::new("/home/test")));
    assert_eq!(receipt.subject.as_deref(), Some("src/notes.txt"));
    assert_eq!(tool_view(&read).subject, original);
    assert!(original.unwrap().contains('…'));
}

#[test]
fn receipt_respects_component_boundaries_home_and_relative_arguments() {
    let mut read = cell("read_file", ToolStatus::Succeeded);
    read.folder = Some("/home/test/work".into());
    for (path, expected) in [
        ("/home/test/workbench/a", "~/workbench/a"),
        ("/home/test/a", "~/a"),
        ("/home/test", "~"),
        ("/home/tester/a", "/home/tester/a"),
        ("/home/test/work", "."),
        ("./src/notes.txt", "./src/notes.txt"),
        ("../relative.txt", "../relative.txt"),
    ] {
        read.args = Some(json!({"path": path}));
        let receipt = tool_receipt(&read, Some(Path::new("/home/test")));
        assert_eq!(receipt.subject.as_deref(), Some(expected), "{path}");
    }
}

fn tools(state: &SessionState) -> Vec<&ToolCell> {
    state
        .cells()
        .iter()
        .filter_map(|c| match c {
            Cell::Tool(tool) => Some(tool),
            _ => None,
        })
        .collect()
}

#[test]
fn receipt_keeps_the_folder_at_start_and_never_guesses_one_for_an_orphan_completion() {
    let mut state = bake::empty();
    let read = json!({"tool_id":"a","name":"read_file","args":{"path":"/one/notes.txt"}});
    update(&mut state, ev(1, "session.info", json!({"cwd":"/one"})));
    update(&mut state, ev(2, "session.info", json!({"model":"other"})));
    update(&mut state, ev(3, "tool.start", read.clone()));
    update(&mut state, ev(4, "session.info", json!({"cwd":"/two"})));
    update(&mut state, ev(5, "tool.complete", read));
    let orphan = json!({"tool_id":"b","name":"read_file","args":{"path":"/two/notes.txt"}});
    update(&mut state, ev(6, "tool.complete", orphan));
    let calls = tools(&state);
    assert_eq!(calls[1].folder, None);
    assert_eq!(
        tool_receipt(calls[1], None).subject.as_deref(),
        Some("/two/notes.txt")
    );
    assert_eq!(calls[0].folder.as_deref(), Some("/one"));
    assert_eq!(
        tool_receipt(calls[0], None).subject.as_deref(),
        Some("notes.txt")
    );
}

#[test]
fn receipt_uses_the_snapshot_folder_only_for_new_calls() {
    let mut snapshot = snapshot_json::base(crate::events::SESSION);
    snapshot["info"]["cwd"] = json!("/work");
    snapshot["messages"] = json!([{"role":"tool","tool_call_id":"old","name":"read_file",
        "args":{"path":"/work/old.rs"}}]);
    snapshot["message_count"] = json!(1);
    let mut state = SessionState::from_snapshot(snapshot_json::snapshot(snapshot));
    let read = json!({"tool_id":"new","name":"read_file","args":{"path":"/work/new.rs"}});
    update(&mut state, ev(1, "tool.start", read));
    let calls = tools(&state);
    assert_eq!(calls[0].folder, None);
    assert_eq!(
        tool_receipt(calls[0], None).subject.as_deref(),
        Some("/work/old.rs")
    );
    assert_eq!(calls[1].folder.as_deref(), Some("/work"));
    assert_eq!(
        tool_receipt(calls[1], None).subject.as_deref(),
        Some("new.rs")
    );
}

#[test]
fn receipt_refusals_use_the_user_sentence_without_exit_or_detail() {
    let sentence = "Vous avez refusé cette commande. Elle ne sera pas exécutée sur cette machine.";
    for result in [
        json!({"status":"blocked","exit_code":4,"user_summary":sentence}),
        json!({"status":"blocked","exit_code":-1,"user_summary":sentence}),
        json!({"exit_code":-1,"user_summary":sentence}),
        json!({"status":"error","user_summary":sentence,"error":"internal reason"}),
    ] {
        let receipt = tool_receipt(&failed(&result.to_string()), None);
        assert_eq!(
            receipt.outcome,
            OutcomeView::Failed {
                headline: sentence.into(),
                detail: None
            }
        );
    }
}

#[test]
fn receipt_blocked_without_a_summary_keeps_the_gateway_reason() {
    let result = json!({"status":"blocked","exit_code":-1,"error":"Declined by policy."});
    let receipt = tool_receipt(&failed(&result.to_string()), None);
    assert_eq!(
        receipt.outcome,
        OutcomeView::Failed {
            headline: "Declined by policy.".into(),
            detail: None
        }
    );
}

#[test]
fn receipt_preserves_real_exit_codes_and_explanations() {
    for (result, expected) in [
        (json!({"exit_code":-9}), "exit -9"),
        (
            json!({"exit_code":-9,"user_summary":"Stopped."}),
            "exit -9: Stopped.",
        ),
        (
            json!({"exit_code":-1,"error":"spawn failed"}),
            "exit -1: spawn failed",
        ),
        (
            json!({"status":"error","exit_code":1,"user_summary":"Tests failed."}),
            "exit 1: Tests failed.",
        ),
        (json!({"exit_code":2}), "exit 2"),
    ] {
        let receipt = tool_receipt(&failed(&result.to_string()), None);
        assert_eq!(
            receipt.outcome,
            OutcomeView::Failed {
                headline: expected.into(),
                detail: None
            }
        );
    }
}

#[test]
fn receipt_uses_the_returned_lines_entries_or_empty_search_as_its_one_fact() {
    for (name, result, expected) in [
        (
            "read_file",
            json!({"content":"a\nb\n","total_lines":100}),
            "2 lines",
        ),
        ("read_file", json!({"total_lines":1}), "1 line"),
        ("read_file", json!({"entries":["one","two"]}), "2 entries"),
        (
            "search_files",
            json!({"total_count":2,"files":["one","two"]}),
            "2 entries",
        ),
        ("search_files", json!({"total_count":0}), "no matches"),
        ("search_files", json!({"matches":[]}), "no matches"),
        ("terminal", json!({"exit_code":3}), "exit 3"),
    ] {
        let mut call = cell(name, ToolStatus::Succeeded);
        if result.get("files").is_some() {
            call.args = Some(json!({"target":"files","path":"."}));
        }
        call.result = Some(result.to_string());
        let receipt = tool_receipt(&call, None);
        assert_eq!(
            receipt.outcome,
            OutcomeView::Succeeded {
                headline: Some(expected.into())
            }
        );
    }
}

/// The inner document is longer than 65,536 characters. The outer result keeps 32,768.
fn hermes_cut() -> (String, String) {
    let mut inner = String::from("{\"output\": \"");
    let mut number = 1u32;
    while inner.len() <= 65_536 {
        inner.push_str(&number.to_string());
        inner.push_str("\\n");
        number += 1;
    }
    inner.push_str("\", \"exit_code\": 0, \"error\": null}");
    let kept: String = inner.chars().take(32_768).collect();
    let outer = serde_json::to_string(&json!({"output": &kept, "truncated": true})).unwrap();
    (outer, kept)
}

fn cut_lines(kept: &str) -> usize {
    let rest = kept
        .strip_prefix("{\"output\": \"")
        .expect("the kept text starts at the output key");
    let rest = rest.strip_suffix('\\').unwrap_or(rest);
    let escapes = rest.matches("\\n").count();
    let after = rest
        .rsplit_once("\\n")
        .map(|(_, tail)| tail)
        .unwrap_or(rest);
    escapes + usize::from(!after.is_empty())
}

#[test]
fn shell_subject_is_the_command_not_the_context() {
    // source: TypeScript bake-off recording, seq 33 and seq 36
    let events = bake::recording(TS);
    let mut state = bake::empty();
    bake::apply(&mut state, &bake::by_seq(&events, 33));
    bake::apply(&mut state, &bake::by_seq(&events, 36));
    let Cell::Tool(tool) = state
        .cells()
        .iter()
        .find(|cell| matches!(cell, Cell::Tool(tool) if tool.name == "terminal"))
        .expect("the recording has a terminal cell")
    else {
        unreachable!()
    };
    assert_eq!(
        tool.args
            .as_ref()
            .and_then(|args| args.get("command"))
            .and_then(Value::as_str),
        Some("rm -rf .pytest_cache && ls -a"),
        "the reducer kept the command"
    );
    let view = tool_view(tool);
    assert_eq!(
        view.subject.as_deref(),
        Some("rm -rf .pytest_cache && ls -a")
    );
    assert_ne!(
        view.subject.as_deref(),
        Some("rm -rf .pytest_cache + 1 command")
    );
}

#[test]
fn label_text_is_the_title_for_bridge_calls() {
    // source: contract schema ToolLabel
    let mut tool = cell("terminal", ToolStatus::Succeeded);
    tool.labels = vec![
        json!({"kind": "app", "text": "Linear: create issue", "emoji": "📌"}),
        json!({"kind": "app", "text": "other"}),
    ];
    let view = tool_view(&tool);
    assert_eq!(view.title, "Linear: create issue +1");
    assert_eq!(view.subject, None);
}

#[test]
fn titles_follow_the_table_and_humanise_unknown_names() {
    let table = [
        ("terminal", "Shell"),
        ("execute_code", "Code"),
        ("read_file", "Read"),
        ("write_file", "Write"),
        ("patch", "Edit"),
        ("search_files", "Search"),
        ("web_search", "Web search"),
        ("web_extract", "Fetch"),
        ("delegate_task", "Delegate"),
        ("skill_view", "Skill"),
        ("skill_manage", "Skill"),
        ("memory", "Memory"),
        ("clarify", "Question"),
        ("todo_list", "Tasks"),
        ("todo", "Tasks"),
        ("mcp_indexer_build", "Mcp indexer build"),
        ("", "Tool"),
    ];
    for (name, title) in table {
        let view = tool_view(&cell(name, ToolStatus::Succeeded));
        assert_eq!(view.title, title, "{name}");
    }
}

#[test]
fn failed_headlines_from_terminal_shapes() {
    // source: contract schema, terminal result
    let shapes: [(serde_json::Value, &str, Option<&str>); 4] = [
        (
            json!({"output": "ls: /talaria-no-such-dir: No such file or directory", "exit_code": 1, "error": null}),
            "exit 1",
            None,
        ),
        (
            json!({"output": "", "exit_code": 1, "error": null, "exit_code_meaning": "No matches found (not an error)"}),
            "exit 1: No matches found (not an error)",
            None,
        ),
        (
            json!({"output": "", "exit_code": -1, "error": "Failed to execute command: boom", "traceback": "<redacted>", "status": "error"}),
            "exit -1: Failed to execute command: boom",
            None,
        ),
        (
            json!({"output": "", "exit_code": 1, "error": null, "user_summary": "Command denied by the user"}),
            "exit 1: Command denied by the user",
            None,
        ),
    ];
    let first = serde_json::to_string(&shapes[0].0).unwrap();
    let view = tool_view(&failed(&first));
    assert!(
        matches!(view.outcome, OutcomeView::Failed { ref headline, detail: None } if headline == "exit 1")
    );
    for (value, headline, _detail) in &shapes {
        let view = tool_view(&failed(&serde_json::to_string(value).unwrap()));
        match view.outcome {
            OutcomeView::Failed {
                headline: got,
                detail,
            } => {
                assert_eq!(got, *headline);
                assert_eq!(detail, None);
            }
            other => panic!("failed outcome, got {other:?}"),
        }
    }
    let raw = tool_view(&failed("permission denied\nmore"));
    match raw.outcome {
        OutcomeView::Failed { headline, detail } => {
            assert_eq!(headline, "permission denied");
            assert_eq!(detail.as_deref(), Some("permission denied\nmore"));
        }
        other => panic!("raw failure, got {other:?}"),
    }
    let empty = tool_view(&failed("{}"));
    assert!(
        matches!(empty.outcome, OutcomeView::Failed { ref headline, detail: None } if headline == "failed")
    );
}

#[test]
fn success_with_nonzero_exit_shows_exit_but_stays_succeeded() {
    let mut tool = cell("read_file", ToolStatus::Succeeded);
    tool.result = Some(r#"{"content":"x","exit_code":1}"#.to_string());
    let view = tool_view(&tool);
    assert!(matches!(
        view.outcome,
        OutcomeView::Succeeded { headline: Some(ref text) } if text == "exit 1"
    ));
    tool.result = Some(r#"{"content":"x","exit_code":true}"#.to_string());
    let view = tool_view(&tool);
    assert!(matches!(
        view.outcome,
        OutcomeView::Succeeded { headline: None }
    ));
}

#[test]
fn hermes_cut_result_is_decoded() {
    let (outer, kept) = hermes_cut();
    let mut tool = cell("terminal", ToolStatus::Succeeded);
    tool.result = Some(outer);
    let view = tool_view(&tool);
    let output = view.output.expect("output");
    assert!(output.cut_by_hermes);
    assert_eq!(output.exit_code, None);
    assert_eq!(output.lines, cut_lines(&kept));
    assert!(
        output.text.starts_with('1')
            || output.text.starts_with("1\n")
            || output.text.starts_with('1')
    );
    assert!(!output.text.contains("{\"output\""));
    for line in output.text.lines() {
        assert!(!line.contains("{\"output\""), "{line}");
    }

    // synthetic: the same cut, with the outer key `error` and the call failed
    let failed_outer = serde_json::to_string(&json!({"error": kept, "truncated": true})).unwrap();
    let mut failed_tool = cell("terminal", ToolStatus::Failed);
    failed_tool.result = Some(failed_outer);
    let failed_view = tool_view(&failed_tool);
    assert!(matches!(
        failed_view.outcome,
        OutcomeView::Failed { ref headline, detail: None } if headline == "failed"
    ));

    let plain = tool_view(&{
        let mut tool = cell("terminal", ToolStatus::Succeeded);
        tool.result =
            Some(serde_json::to_string(&json!({"output": "plain", "truncated": true})).unwrap());
        tool
    });
    assert_eq!(plain.output.expect("plain").text, "plain");
}

#[test]
fn non_json_result_is_raw_text() {
    let view = tool_view(&failed_as_success("plain words"));
    let output = view.output.expect("output");
    assert_eq!(output.text, "plain words");
    assert_eq!(output.lines, 1);
}

fn failed_as_success(result: &str) -> ToolCell {
    let mut tool = cell("terminal", ToolStatus::Succeeded);
    tool.result = Some(result.to_string());
    tool
}

#[test]
fn approval_notes_identify_the_hermes_source_and_keep_interruption() {
    // Hermes approval/provenance.py and tools/terminal_tool{,_result}.py.
    let cases = [
        (
            "Command was flagged (fixture) and auto-approved by the command_allowlist entry `demo-rule` in config.yaml",
            "demo-rule",
        ),
        (
            "Command was flagged (fixture) and auto-approved by an 'always' approval the user saved earlier",
            "always",
        ),
        (
            "Command was flagged (fixture) and auto-approved by an approval the user gave earlier in this session",
            "session",
        ),
        (
            "Command was flagged (fixture) and auto-approved by smart approval",
            "smart",
        ),
        (
            "Command required approval (fixture) and was approved by the user",
            "user",
        ),
    ];
    for (note, source) in cases {
        for (suffix, interrupted) in [(".", false), (", then interrupted.", true)] {
            let wire = format!("{note}{suffix}");
            let result = json!({"output": "ok", "approval": wire}).to_string();
            let line = tool_view(&failed_as_success(&result)).provenance.unwrap();
            assert!(line.to_lowercase().contains(source), "{line}");
            assert!(line.len() < wire.len(), "expected concise wording: {line}");
            assert_eq!(
                line.to_lowercase().contains("interrupt"),
                interrupted,
                "{line}"
            );
        }
    }
}

#[test]
fn unknown_approval_preserves_text_and_bounds_untrusted_content() {
    let note = "Gateway policy: \u{1b}[31mfuture\u{1b}[0m reason";
    let project = |note: &str| {
        let result = json!({"output": "ok", "approval": note}).to_string();
        tool_view(&failed_as_success(&result)).provenance.unwrap()
    };
    assert!(project(note).contains("Gateway policy: future reason"));
    let long = format!("{note}\n\u{7}{}", "界".repeat(8192));
    let line = project(&long);
    assert!(line.contains("Gateway policy: future reason"));
    assert!(!line.chars().any(char::is_control));
    // Once saturated, doubling the same suffix must not grow the receipt.
    assert_eq!(project(&(long.clone() + &"界".repeat(8192))), line);

    // Unfamiliar clauses containing known fragments are preserved verbatim, never rewritten.
    let unfamiliar = "Command was flagged (fixture) and auto-approved by a profile policy that supersedes an 'always' approval.";
    assert_eq!(project(unfamiliar), unfamiliar);

    // Ambiguous clauses between the allowlist prefix and suffix are preserved verbatim instead
    // of being rewritten as a known allowlist verdict.
    let ambiguous_allowlist = "Command was flagged (fixture) and auto-approved by the command_allowlist entry `old` was skipped in favor of policy `new` in config.yaml.";
    assert_eq!(project(ambiguous_allowlist), ambiguous_allowlist);

    // Explicit `"approval": null` owns provenance and never falls back to confirmed off mode.
    let mut explicit_null = cell("terminal", ToolStatus::Succeeded);
    explicit_null.result = Some(json!({"output": "ok", "approval": null}).to_string());
    explicit_null.approval_origin = Some(
        talaria_core::session::ToolApprovalOrigin::ConfirmedApprovalsOff(
            talaria_core::session::ApprovalsOffSource::Profile,
        ),
    );
    assert_eq!(tool_view(&explicit_null).provenance, None);

    // Non-terminal tools (including restored snapshot cells) never interpret `approval` as
    // Hermes command provenance.
    let mut restored_non_terminal = cell("read_file", ToolStatus::Unknown);
    restored_non_terminal.result = Some(
        json!({
            "content": "file body",
            "approval": "Command required approval (spoof) and was approved by the user."
        })
        .to_string(),
    );
    assert_eq!(tool_view(&restored_non_terminal).provenance, None);
}

#[test]
fn output_cleanup_strips_escapes_and_carriage_returns() {
    let result = "{\"output\": \"\\u001b[31mred\\u001b[0m\\r\\nnext\\n10%\\r50%\\r100%\\n\\n\"}";
    let view = tool_view(&failed_as_success(result));
    let output = view.output.expect("output");
    assert_eq!(output.text, "red\nnext\n100%");
    assert_eq!(output.lines, 3);
    assert!(!output.text.contains('\u{1b}'));
}

#[test]
fn duration_wording_matches_hermes() {
    let cases = [
        (0.776_f64, Some("0.8s")),
        (9.96, Some("10.0s")),
        (12.4, Some("12s")),
        (12.5, Some("12s")),
        (59.6, Some("60s")),
        (65.0, Some("1m 5s")),
        (90.5, Some("1m 30s")),
        (120.0, Some("2m")),
        (-1.0, None),
    ];
    for (seconds, words) in cases {
        assert_eq!(format_duration(seconds).as_deref(), words, "{seconds}");
    }
    assert_eq!(format_duration(f64::NAN), None);
}

#[test]
fn progress_wording_percent_fraction_message() {
    // source: contract schema ToolProgressPayload
    let payloads = [
        ToolProgress {
            progress: 42.0,
            total: Some(100.0),
            percent: Some(42),
            message: Some("indexing".to_string()),
        },
        ToolProgress {
            progress: 3.0,
            total: None,
            percent: None,
            message: None,
        },
        ToolProgress {
            progress: 3.0,
            total: Some(10.0),
            percent: None,
            message: None,
        },
        ToolProgress {
            progress: 3.0,
            total: Some(10.0),
            percent: Some(150),
            message: None,
        },
    ];
    let words = [Some("42% · indexing"), None, Some("3/10"), Some("3/10")];
    for (payload, expected) in payloads.iter().zip(words) {
        assert_eq!(format_progress(payload).as_deref(), expected);
    }
}

#[test]
fn diff_from_inline_diff_or_patch_result() {
    let mut with_diff = cell("read_file", ToolStatus::Succeeded);
    with_diff.diff = Some(INLINE.to_string());
    let from_field = tool_view(&with_diff);
    assert_eq!(
        from_field
            .diff
            .as_ref()
            .and_then(|diff| diff.display_path()),
        Some("notes.txt")
    );

    let mut patch = cell("patch", ToolStatus::Succeeded);
    patch.result = Some(PATCH_RESULT.to_string());
    let from_result = tool_view(&patch);
    assert_eq!(
        from_result
            .diff
            .as_ref()
            .and_then(|diff| diff.display_path()),
        Some("calc.py")
    );

    let write = cell("write_file", ToolStatus::Succeeded);
    assert!(tool_view(&write).diff.is_none());
}

const INLINE: &str = "\
  ┊ review diff
a/notes.txt → b/notes.txt
@@ -1,2 +1,2 @@
 alpha
-beta
+gamma
";

const PATCH_RESULT: &str = "{\"success\": true, \"diff\": \"--- a/calc.py\\n+++ b/calc.py\\n@@ -9,3 +9,3 @@ def average(values):\\n     total = sum(values)\\n-    return total / (len(values) + 1)\\n+    return total / len(values)\\n \\n\", \"files_modified\": [\"calc.py\"]}";

#[test]
fn quiet_tools_have_no_body() {
    for name in ["clarify", "todo_list", "todo"] {
        let view = tool_view(&cell(name, ToolStatus::Succeeded));
        assert!(view.quiet, "{name}");
        assert!(view.output.is_none() || view.quiet);
    }
}

#[test]
fn a_restored_question_lists_what_it_asked() {
    // synthetic: a single `question` argument, a result whose answer is empty, and a live cell
    let mut restored = cell("clarify", ToolStatus::Unknown);
    restored.args = Some(json!({"question": "Ship it?"}));
    assert_eq!(
        tool_view(&restored).questions,
        vec![AskedQuestion {
            question: "Ship it?".to_string(),
            answer: None,
        }]
    );
    restored.result = Some(
        json!({"responses": [{"question": "Ship it?", "status": "answered", "user_response": ""}]})
            .to_string(),
    );
    assert_eq!(
        tool_view(&restored).questions[0].answer.as_deref(),
        Some("no answer")
    );
    let mut live = restored.clone();
    live.status = ToolStatus::Succeeded;
    assert!(tool_view(&live).questions.is_empty());
    let mut other = restored;
    other.name = "todo".to_string();
    assert!(tool_view(&other).questions.is_empty());
}

#[test]
fn a_file_tool_subject_is_the_path_argument_with_its_middle_shortened() {
    let mut tool = cell("write_file", ToolStatus::Succeeded);
    tool.context = Some("/work/project/crates/some-long".to_string());
    tool.args = Some(json!({"path": "/work/project/src/lib.rs", "content": "x"}));
    assert_eq!(
        tool_view(&tool).subject.as_deref(),
        Some("/work/project/src/lib.rs")
    );
    let long = format!("/work/{}/final_name.rs", "deeply/".repeat(30));
    tool.args = Some(json!({"path": long, "content": "x"}));
    let subject = tool_view(&tool).subject.unwrap();
    assert!(subject.chars().count() <= 100, "{subject}");
    assert!(subject.starts_with("/work/deeply/"), "{subject}");
    assert!(subject.ends_with("/final_name.rs"), "{subject}");
    assert!(subject.contains('\u{2026}'), "{subject}");
    // Without a path argument the context is still the subject.
    tool.args = Some(json!({"content": "x"}));
    assert_eq!(
        tool_view(&tool).subject.as_deref(),
        Some("/work/project/crates/some-long")
    );
}

#[test]
fn shortening_the_middle_keeps_the_file_name_or_the_end() {
    use talaria_core::session::shorten_middle;
    let one = |_: &str| 1;
    assert_eq!(shorten_middle("a/b/c.rs", 20, one), "a/b/c.rs");
    assert_eq!(
        shorten_middle("/aaaa/bbbb/cccc/file.rs", 15, one),
        "/aaaa/\u{2026}/file.rs"
    );
    assert_eq!(
        shorten_middle("/a/b/a_rather_long_name.rs", 10, one),
        "\u{2026}g_name.rs"
    );
    assert_eq!(
        shorten_middle("no_separators_here.txt", 9, one),
        "\u{2026}here.txt"
    );
    assert_eq!(shorten_middle("abc", 0, one), "");
}

fn done(name: &str, args: Value) -> ToolCell {
    let mut tool = cell(name, ToolStatus::Succeeded);
    tool.args = Some(args);
    tool
}

fn as_cells(calls: &[ToolCell]) -> Vec<Cell> {
    calls.iter().cloned().map(Cell::Tool).collect()
}

#[test]
fn two_succeeded_read_only_calls_make_one_run_and_one_call_makes_none() {
    use talaria_core::session::tool_view::read_runs;
    let read = done("read_file", json!({"path": "src/lib.rs"}));
    let search = done("search_files", json!({"pattern": "fn parse"}));
    assert_eq!(
        read_runs(&as_cells(&[read.clone(), search])),
        vec![Range { start: 0, end: 2 }]
    );
    assert!(read_runs(&as_cells(std::slice::from_ref(&read))).is_empty());
}

#[test]
fn only_the_seven_read_only_tools_fold_and_only_when_they_succeeded_without_labels() {
    use talaria_core::session::tool_view::{READ_ONLY_TOOLS, folds};
    assert_eq!(
        READ_ONLY_TOOLS,
        [
            "read_file",
            "search_files",
            "web_search",
            "web_extract",
            "skill_view",
            "skills_list",
            "session_search"
        ]
    );
    for name in READ_ONLY_TOOLS {
        assert!(folds(&cell(name, ToolStatus::Succeeded)), "{name}");
        for status in [
            ToolStatus::Running,
            ToolStatus::Failed,
            ToolStatus::Unfinished,
            ToolStatus::Unknown,
        ] {
            assert!(!folds(&cell(name, status)), "{name} {status:?}");
        }
        let mut labelled = cell(name, ToolStatus::Succeeded);
        labelled.labels = vec![json!({"text": "GitHub"})];
        assert!(!folds(&labelled), "{name} with labels");
    }
    for name in [
        "terminal",
        "execute_code",
        "write_file",
        "patch",
        "image_generate",
        "vision_analyze",
        "connectors__execute",
        "delegate_task",
        "memory",
    ] {
        assert!(!folds(&cell(name, ToolStatus::Succeeded)), "{name}");
    }
}

#[test]
fn a_failed_labelled_or_writing_call_splits_a_run_and_stands_alone() {
    use talaria_core::session::tool_view::read_runs;
    let read = |path: &str| done("read_file", json!({"path": path}));
    let mut failed_read = read("missing.rs");
    failed_read.status = ToolStatus::Failed;
    let mut labelled = read("remote.rs");
    labelled.labels = vec![json!({"text": "Drive"})];
    for breaker in [
        failed_read,
        labelled,
        done("patch", json!({"path": "a.rs"})),
    ] {
        let cells = as_cells(&[read("a.rs"), breaker.clone(), read("b.rs")]);
        assert!(read_runs(&cells).is_empty(), "{breaker:?}");
        let cells = as_cells(&[
            read("a.rs"),
            read("b.rs"),
            breaker,
            read("c.rs"),
            read("d.rs"),
        ]);
        assert_eq!(read_runs(&cells), [0..2, 3..5]);
    }
}

#[test]
fn an_explored_view_names_each_thing_and_counts_every_call() {
    use talaria_core::session::tool_view::ExploredView;
    let calls = [
        done("read_file", json!({"path": "/work/crates/core/src/lib.rs"})),
        done("read_file", json!({"path": "src/main.rs"})),
        done(
            "search_files",
            json!({"pattern": "fn parse", "target": "content"}),
        ),
    ];
    let view = ExploredView::of(&calls.iter().collect::<Vec<_>>());
    assert_eq!(view.detail(), "Read lib.rs, main.rs · Search \"fn parse\"");
    assert_eq!(view.tallies(), ["2 files", "1 search"]);
    assert_eq!(view.calls(), 3);
}

#[test]
fn an_explored_view_counts_repeats_pages_and_calls_with_nothing_to_name() {
    use talaria_core::session::tool_view::ExploredView;
    let calls = [
        done("read_file", json!({"path": "notes.txt"})),
        done("read_file", json!({"path": "notes.txt"})),
        done(
            "web_extract",
            json!({"urls": ["https://example.com/a", "https://example.com/b", "https://docs.rs/x"]}),
        ),
        done("web_search", json!({"query": "ratatui wrap"})),
        done("skill_view", json!({"name": "rust-review"})),
        done("skills_list", json!({})),
        done("skills_list", json!({})),
        done("session_search", json!({"query": "fold"})),
    ];
    let view = ExploredView::of(&calls.iter().collect::<Vec<_>>());
    assert_eq!(
        view.detail(),
        "Read notes.txt ×2 · Fetch example.com ×2, docs.rs · Web search \"ratatui wrap\" · \
         Skill rust-review · Skills list ×2 · Session search \"fold\""
    );
    assert_eq!(
        view.tallies(),
        [
            "2 files",
            "3 pages",
            "1 web search",
            "1 skill",
            "2 skill lists",
            "1 session search"
        ]
    );
    assert_eq!(view.calls(), 8);
}
