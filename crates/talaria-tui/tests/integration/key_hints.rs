//! What stands in a hint is exactly what works.
//!
//! A letter in a hint is the letter as it is typed: `x remove` is the key alone, and `X discard`
//! is the key with Shift. Two things hold the rule for every page. A label that comes from the
//! key map reads back as the chord it names, which a test beside the key map checks. And each
//! letter that a source file writes into a hint is a key that the page of this file takes,
//! exactly as it is written: that is checked here.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use talaria_tui::keys::{Key, KeyChord, KeyCode, KeyContext, KeyKind, KeyMap, Mods};

/// Where the keys of a hint are read.
enum Keys {
    /// The key map, on this screen.
    Map(KeyContext),
    /// This source file, for keys that are fixed.
    File(&'static str),
}
use Keys::{File, Map};

const PROFILES: &[Keys] = &[
    Map(KeyContext::Profiles),
    File("talaria-core/src/profiles/mod.rs"),
];
const CAPABILITIES: &[Keys] = &[Map(KeyContext::Capabilities)];
const CONNECTORS: &[Keys] = &[Map(KeyContext::Connectors)];
const CRON: &[Keys] = &[Map(KeyContext::Cron), File("talaria-core/src/cron/mod.rs")];
const FLEET: &[Keys] = &[
    Map(KeyContext::Fleet),
    File("talaria-core/src/fleet_view/state.rs"),
];
const HOSTS: &[Keys] = &[Map(KeyContext::Hosts)];
const INSTRUCTIONS: &[Keys] = &[File("talaria-tui/src/instructions_view.rs")];
const KANBAN: &[Keys] = &[File("talaria-core/src/kanban/state.rs")];
const MCP: &[Keys] = &[Map(KeyContext::Mcp), File("talaria-core/src/mcp/mod.rs")];
const PICKER: &[Keys] = &[
    Map(KeyContext::SessionPicker),
    File("talaria-cli/src/run.rs"),
];
const QUEUE: &[Keys] = &[Map(KeyContext::QueueSelection)];
const RESULTS: &[Keys] = &[File("talaria-tui/src/workflow_results.rs")];
const ROLES: &[Keys] = &[
    Map(KeyContext::ModelRoles),
    File("talaria-core/src/model_roles/keys.rs"),
];
const SETTINGS: &[Keys] = &[
    Map(KeyContext::Settings),
    File("talaria-core/src/settings/state.rs"),
];
const CHARTER: &[Keys] = &[
    File("talaria-app/src/swarm_charter/editor.rs"),
    File("talaria-app/src/drafts/limit.rs"),
];
const PLANNER: &[Keys] = &[
    File("talaria-app/src/hivecode_plan.rs"),
    File("talaria-app/src/hivecode_plan/editor.rs"),
    File("talaria-app/src/drafts/limit.rs"),
];
const WORKFLOW: &[Keys] = &[Map(KeyContext::WorkflowProgress)];

/// Each source file that writes letters into hints, with the place that reads its keys.
const PAGES: &[(&str, &[Keys])] = &[
    (
        "talaria-app/src/app.rs",
        &[
            File("talaria-tui/src/workflow_results.rs"),
            Map(KeyContext::Review),
        ],
    ),
    ("talaria-app/src/hosts.rs", HOSTS),
    ("talaria-app/src/instructions.rs", INSTRUCTIONS),
    (
        "talaria-app/src/subagents/hub.rs",
        &[Map(KeyContext::Agents)],
    ),
    ("talaria-app/src/swarm_charter/editor/wish.rs", CHARTER),
    ("talaria-app/src/switch.rs", HOSTS),
    (
        "talaria-cli/src/run.rs",
        &[File("talaria-tui/src/composer/vim.rs")],
    ),
    ("talaria-core/src/capabilities/state.rs", CAPABILITIES),
    (
        "talaria-core/src/capabilities/state/manage.rs",
        CAPABILITIES,
    ),
    (
        "talaria-core/src/capabilities/state/toolset.rs",
        CAPABILITIES,
    ),
    ("talaria-core/src/capabilities/text.rs", CAPABILITIES),
    (
        "talaria-core/src/configure/state.rs",
        &[Map(KeyContext::Configure)],
    ),
    ("talaria-core/src/connectors/projection.rs", CONNECTORS),
    ("talaria-core/src/connectors/reducer.rs", CONNECTORS),
    ("talaria-core/src/connectors/webhooks.rs", CONNECTORS),
    ("talaria-core/src/cron/edit.rs", CRON),
    ("talaria-core/src/cron/mod.rs", CRON),
    ("talaria-core/src/cron/run_now.rs", CRON),
    ("talaria-core/src/cron/stop.rs", CRON),
    ("talaria-core/src/directory/state.rs", PICKER),
    ("talaria-core/src/doctor.rs", &[Map(KeyContext::Doctor)]),
    ("talaria-core/src/fleet_view/state.rs", FLEET),
    ("talaria-core/src/fleet_view/steer.rs", FLEET),
    ("talaria-core/src/kanban/state.rs", KANBAN),
    ("talaria-core/src/mcp/text.rs", MCP),
    ("talaria-core/src/mcp/tools.rs", MCP),
    (
        "talaria-core/src/memory/state/rendering.rs",
        &[Map(KeyContext::Memory)],
    ),
    ("talaria-core/src/model_roles/items.rs", ROLES),
    ("talaria-core/src/model_roles/routing/page.rs", ROLES),
    ("talaria-core/src/model_roles/routing/review.rs", ROLES),
    ("talaria-core/src/model_roles/text.rs", ROLES),
    ("talaria-core/src/model_roles/view.rs", ROLES),
    ("talaria-core/src/profiles/mod.rs", PROFILES),
    ("talaria-core/src/profiles/text.rs", PROFILES),
    (
        "talaria-core/src/providers/mod.rs",
        &[
            Map(KeyContext::Providers),
            File("talaria-core/src/providers/mod.rs"),
        ],
    ),
    ("talaria-core/src/queue/notices.rs", QUEUE),
    (
        "talaria-core/src/review/state.rs",
        &[Map(KeyContext::Review)],
    ),
    (
        "talaria-core/src/rewind/text.rs",
        &[File("talaria-tui/src/rewind.rs")],
    ),
    ("talaria-core/src/settings/state.rs", SETTINGS),
    (
        "talaria-tui/src/background.rs",
        &[File("talaria-tui/src/background.rs")],
    ),
    ("talaria-tui/src/capabilities/mod.rs", CAPABILITIES),
    (
        "talaria-tui/src/configure/draw.rs",
        &[Map(KeyContext::Configure)],
    ),
    ("talaria-tui/src/connectors/mod.rs", CONNECTORS),
    ("talaria-tui/src/cron/first_reply.rs", CRON),
    ("talaria-tui/src/doctor_view.rs", &[Map(KeyContext::Doctor)]),
    ("talaria-tui/src/fleet_view/peek.rs", FLEET),
    ("talaria-tui/src/hivecode_plan.rs", PLANNER),
    ("talaria-tui/src/hivecode_plan/graph.rs", PLANNER),
    ("talaria-tui/src/instructions_view.rs", INSTRUCTIONS),
    ("talaria-tui/src/kanban_view.rs", KANBAN),
    (
        "talaria-tui/src/key_sheet.rs",
        &[
            File("talaria-app/src/hivecode_plan/editor.rs"),
            File("talaria-app/src/swarm_charter/editor.rs"),
            File("talaria-app/src/drafts/limit.rs"),
        ],
    ),
    (
        "talaria-tui/src/model_picker.rs",
        &[File("talaria-cli/src/run.rs")],
    ),
    ("talaria-tui/src/pager/mod.rs", &[Map(KeyContext::Pager)]),
    (
        "talaria-tui/src/permission_rules_view.rs",
        &[File("talaria-tui/src/permission_rules_view.rs")],
    ),
    (
        "talaria-tui/src/prompts/stack.rs",
        &[File("talaria-tui/src/prompts/stack.rs")],
    ),
    ("talaria-tui/src/put_away.rs", PICKER),
    ("talaria-tui/src/queue/preview.rs", QUEUE),
    (
        "talaria-tui/src/replay/player.rs",
        &[File("talaria-tui/src/replay/player.rs")],
    ),
    ("talaria-tui/src/session_picker/foreign.rs", PICKER),
    ("talaria-tui/src/settings.rs", SETTINGS),
    ("talaria-tui/src/swarm_charter.rs", CHARTER),
    ("talaria-tui/src/workflow_results.rs", RESULTS),
    ("talaria-tui/src/workflow_view/model.rs", WORKFLOW),
    ("talaria-tui/src/workflow_view/raise.rs", WORKFLOW),
    ("talaria-tui/src/workflow_view/step.rs", WORKFLOW),
];

/// Texts that look like a hint and are none, each with the letter it starts with.
const NO_HINTS: &[(&str, char)] = &[
    // The number behind an option on the command line.
    ("N is for the whole run, so it has to be {least}.", 'N'),
];

#[test]
fn each_letter_in_a_hint_is_a_key_that_the_page_takes() {
    let pages: BTreeMap<&str, &[Keys]> = PAGES.iter().copied().collect();
    let mut wrong = Vec::new();
    let mut with_hints = BTreeSet::new();
    for path in sources() {
        let name = path
            .strip_prefix(crates())
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let code = without_tests(&fs::read_to_string(&path).unwrap());
        for literal in literals(&code) {
            for letter in letters(&literal, &code) {
                if NO_HINTS.contains(&(literal.text.as_str(), letter)) {
                    continue;
                }
                let line = code[..literal.start].lines().count();
                let place = format!("{name}:{line} \"{}\"", literal.text);
                with_hints.insert(name.clone());
                match pages.get(name.as_str()) {
                    None => wrong.push(format!(
                        "{place}: name the place that reads these keys in PAGES of this test"
                    )),
                    Some(keys) if !keys.iter().any(|keys| takes(keys, letter)) => {
                        wrong.push(format!(
                            "{place}: {letter} does nothing there. A letter stands as it is \
                             typed: a small one for the key alone, a capital for the key with Shift"
                        ));
                    }
                    Some(_) => {}
                }
            }
        }
    }
    for name in pages.keys().filter(|name| !with_hints.contains(**name)) {
        wrong.push(format!("{name} has no hint any more: take it out of PAGES"));
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

#[test]
fn the_search_for_hints_finds_every_way_they_are_written() {
    for (code, expected) in [
        (r#"let a = "↑↓ move · x remove · X discard";"#, "xX"),
        (r#"let a = "Enter open  e effort  Esc close";"#, "e"),
        (r#"let a = "n N next/prev \u{b7} K/J move";"#, "nNKJ"),
        (r#"let a = "Gone. Press r to read it again.";"#, "r"),
        (r#"let a = "Saved. R opens the doctor.";"#, "R"),
        (r#"let a = [("D", "clear field"), ("t", "test")];"#, "Dt"),
        (r#"let a = "[G] Dependency graph";"#, "G"),
        (r#"let a = "a/"; let b = "a/?";"#, ""),
        (r#"let a = "g/Enter Editor  Esc Chat";"#, "g"),
        (r#"let a = "Enter for one run, s for this session";"#, ""),
        (
            r#"let a = "Press a different key. Press a to add one.";"#,
            "a",
        ),
        (
            r#"let a = ("Ctrl+S review", "a file", "I am here", "Up/Down");"#,
            "",
        ),
        ("// \"x remove\"\nlet a = '\"'; let b = \"c copy\";", "c"),
    ] {
        let found: String = literals(code)
            .iter()
            .flat_map(|literal| letters(literal, code))
            .collect();
        assert_eq!(found, expected, "{code}");
    }
}

/// Whether `keys` take `letter` exactly as it is written.
fn takes(keys: &Keys, letter: char) -> bool {
    match keys {
        Map(context) => {
            let map = KeyMap::defaults();
            let pressed = Key {
                code: KeyCode::Char(letter),
                mods: Mods {
                    shift: letter.is_uppercase(),
                    ..Mods::default()
                },
                kind: KeyKind::Press,
            };
            map.rows()
                .iter()
                .filter(|row| row.context == *context)
                .flat_map(|row| &row.chords)
                .any(|label| {
                    KeyChord::parse(label, *context).is_ok_and(|chord| chord.matches(&pressed))
                })
        }
        File(name) => {
            let code = without_tests(&fs::read_to_string(crates().join(name)).unwrap());
            // Where both work, a hint shows the small letter. A capital means that Shift is needed.
            let small = letter.to_ascii_lowercase();
            let capital = small.to_ascii_uppercase();
            let pair = format!("'{small}' | '{capital}'");
            // Code that asks which of the two it is gives the capital a meaning of its own.
            let is_other = code.contains(&format!("== '{small}'"))
                || code.matches(&format!("'{capital}'")).count() > code.matches(&pair).count();
            let takes_both = code.contains("Char(c) => Some(c.to_ascii_lowercase())")
                || code.contains(&pair) && !is_other;
            code.contains(&format!("'{letter}'")) && !(letter.is_uppercase() && takes_both)
        }
    }
}

fn crates() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// The sources that draw pages or write what they say.
fn sources() -> Vec<PathBuf> {
    fn walk(folder: &Path, found: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if path.is_dir() {
                if !name.ends_with("tests") {
                    walk(&path, found);
                }
            } else if name.ends_with(".rs") && !name.ends_with("tests.rs") {
                found.push(path);
            }
        }
    }
    let mut found = vec![crates().join("talaria-cli/src/run.rs")];
    for name in ["talaria-core", "talaria-app", "talaria-tui"] {
        walk(&crates().join(name).join("src"), &mut found);
    }
    found.sort();
    found
}

/// The code with the lines of its test modules left empty.
fn without_tests(code: &str) -> String {
    let mut kept = String::with_capacity(code.len());
    let mut lines = code.lines().peekable();
    while let Some(line) = lines.next() {
        let is_test_module = line.trim() == "#[cfg(test)]"
            && lines
                .peek()
                .is_some_and(|next| next.contains("mod ") && next.ends_with('{'));
        kept.push_str(if is_test_module { "" } else { line });
        kept.push('\n');
        if is_test_module {
            let end = format!("{}}}", &line[..line.len() - line.trim_start().len()]);
            for skipped in lines.by_ref() {
                kept.push('\n');
                if skipped == end {
                    break;
                }
            }
        }
    }
    kept
}

/// A string in the source: where it starts and ends, and what it says.
struct Literal {
    start: usize,
    end: usize,
    text: String,
}

/// Every string of the code, without comments.
fn literals(code: &str) -> Vec<Literal> {
    let bytes = code.as_bytes();
    let mut found = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let rest = &code[at..];
        let is_word = at > 0 && (bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_');
        if rest.starts_with("//") {
            at += rest.find('\n').unwrap_or(rest.len());
        } else if !is_word && (rest.starts_with("r\"") || rest.starts_with("r#")) {
            let hashes = rest[1..].chars().take_while(|c| *c == '#').count();
            let from = at + 2 + hashes;
            if bytes.get(from - 1) != Some(&b'"') {
                at += 1;
                continue;
            }
            let close = format!("\"{}", "#".repeat(hashes));
            let to = from + code[from..].find(&close).unwrap();
            found.push(Literal {
                start: at,
                end: to + close.len(),
                text: code[from..to].to_owned(),
            });
            at = to + close.len();
        } else if let Some(quoted) = rest.strip_prefix('\'') {
            // A lifetime has no closing quote behind its first letter.
            let first = quoted.chars().next().map_or(0, char::len_utf8);
            at += if quoted.starts_with('\\') {
                3 + quoted[2..].find('\'').unwrap() + 1
            } else if quoted[first..].starts_with('\'') {
                first + 2
            } else {
                1
            };
        } else if rest.starts_with('"') {
            let mut to = at + 1;
            while bytes[to] != b'"' {
                to += if bytes[to] == b'\\' { 2 } else { 1 };
            }
            found.push(Literal {
                start: at,
                end: to + 1,
                text: spoken(&code[at + 1..to]),
            });
            at = to + 1;
        } else {
            at += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
    found
}

/// What a string with escapes says. A character that only decides about the place, such as a
/// line break, counts as a gap.
fn spoken(text: &str) -> String {
    let mut said = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('\\') {
        said.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        if let Some(code) = rest.strip_prefix("u{") {
            let to = code.find('}').unwrap();
            let c = u32::from_str_radix(&code[..to], 16)
                .ok()
                .and_then(char::from_u32);
            said.extend(c);
            rest = &code[to + 1..];
        } else if rest.starts_with('\n') {
            rest = rest.trim_start();
        } else {
            let c = rest.chars().next().unwrap();
            said.push_str(match c {
                '"' => "\"",
                '\\' => "\\",
                '\'' => "'",
                _ => "  ",
            });
            rest = &rest[c.len_utf8()..];
        }
    }
    said.push_str(rest);
    said
}

/// The letters that a string names as keys.
fn letters(literal: &Literal, code: &str) -> Vec<char> {
    let text = &literal.text;
    let mut found = Vec::new();
    // `("x", "remove")`: the key and what it does.
    if let Some(letter) = alone(text)
        && code[..literal.start].trim_end().ends_with('(')
        && let Some(next) = code[literal.end..].trim_start().strip_prefix(',')
        && ["\"", "if ", "format!", "match "]
            .iter()
            .any(|start| next.trim_start().starts_with(start))
    {
        return vec![letter];
    }
    // `x remove · X discard`, `e effort  Esc close`, `K/J move`, `[G] Graph`.
    let gaps = text.replace("  ", "·").replace('│', "·");
    let parts: Vec<&str> = gaps
        .split('·')
        .map(|part| part.trim_matches([' ', '.']))
        .collect();
    for part in &parts {
        let mut words = part.split(' ');
        let first = words.next().unwrap_or_default();
        // `g/Enter`, but not the `a/` in front of a path.
        let is_named = |part: &str| {
            alone(part).is_some() || part.len() > 1 && part.starts_with(char::is_uppercase)
        };
        if first.contains('/') && first.split('/').all(is_named) {
            found.extend(first.split('/').filter_map(alone));
            continue;
        }
        let Some(letter) = alone(first.trim_matches(['[', ']'])) else {
            continue;
        };
        let words: Vec<&str> = words.collect();
        let more: Vec<char> = words.iter().map_while(|word| alone(word)).collect();
        if !more.is_empty() {
            found.push(letter);
            found.extend(more);
            continue;
        }
        let says = words
            .first()
            .is_some_and(|word| word.starts_with(|c: char| c.is_ascii_alphabetic()));
        // "a file" and "I am" start a sentence.
        let is_sentence =
            matches!(letter, 'a' | 'A' | 'I') && (parts.len() == 1 || words.len() > 4);
        if says && !is_sentence {
            found.push(letter);
        }
    }
    // "Press r to try again", "Saved. R opens the doctor."
    let words: Vec<&str> = text.split_whitespace().collect();
    for at in 1..words.len() {
        let pair = &words[at - 1..words.len().min(at + 2)];
        let letter = alone(pair[1].trim_end_matches(['.', ',', ';', ':', '?', ')']));
        let is_press = matches!(
            pair[0].trim_start_matches('(').to_lowercase().as_str(),
            "press" | "presses" | "pressing"
        );
        let starts = pair[0].ends_with(['.', ':', ';', ','])
            && letter.is_some_and(|c| c.is_ascii_uppercase() && !matches!(c, 'A' | 'I'))
            && alone(pair[1]).is_some();
        // "press a different key"
        let is_article = letter == Some('a')
            && !matches!(
                pair.get(2),
                None | Some(&("to" | "again" | "on" | "in" | "and" | "or"))
            );
        if let Some(letter) = letter
            && ((is_press && !is_article) || starts)
        {
            found.push(letter);
        }
    }
    found
}

/// The letter that `text` consists of.
fn alone(text: &str) -> Option<char> {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_alphabetic() => Some(c),
        _ => None,
    }
}
