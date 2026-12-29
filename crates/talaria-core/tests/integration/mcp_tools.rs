//! Switching single tools of a server: what is shown, what is sent and what is called saved.
use hermes_contract::schemas::McpServerSummary;
use serde_json::{Value, json};
use std::time::Instant;
use talaria_core::mcp::{
    Failure, McpAction, McpEffect, McpInput, McpKey, McpOpen, McpState, McpTab, ToolLists,
    ToolMark, update, view,
};

const BOOKS: [&str; 5] = [
    "add_book",
    "delete_book",
    "delete_shelf",
    "find_book",
    "list_books",
];

struct Screen {
    state: McpState,
    now: Instant,
    /// The configuration that the pretended Hermes holds.
    tools: Value,
    extra: Value,
    turn: u64,
    /// The filter in the profile's file, and whether the last read asked for it.
    own: Option<Value>,
    asked_own: bool,
}

impl Screen {
    /// `/mcp` with one server, before its page is open.
    fn list(tools: Value, extra: Value) -> Self {
        let now = Instant::now();
        let mut screen = Self {
            state: McpState::default(),
            now,
            tools,
            extra,
            turn: 0,
            own: None,
            asked_own: false,
        };
        screen.input(McpInput::Open {
            open: McpOpen::Tab(McpTab::Servers),
            profile_name: "fixture".into(),
            connected: true,
            over_ssh: false,
            foreground: None,
        });
        let servers = screen.servers();
        screen.input(McpInput::ListLoaded(Ok(servers)));
        screen
    }

    /// The page of the server, with its filter read and its tools shown.
    fn page(tools: Value) -> Self {
        Self::page_of(tools, &BOOKS)
    }

    fn page_of(tools: Value, names: &[&str]) -> Self {
        let mut screen = Self::list(tools, json!({}));
        screen.key(McpKey::Enter);
        screen.answer_read();
        assert!(matches!(
            screen.action(McpAction::Test).as_slice(),
            [McpEffect::Test { name }] if name == "books"
        ));
        screen.tested(names);
        screen
    }

    fn servers(&self) -> Vec<McpServerSummary> {
        let mut row = json!({"name":"books","transport":"stdio","command":"python3","args":[],
            "env":[],"enabled":true,"source":"config","tools":self.tools});
        row.as_object_mut()
            .unwrap()
            .extend(self.extra.as_object().unwrap().clone());
        vec![serde_json::from_value(row).unwrap()]
    }

    fn input(&mut self, input: McpInput) -> Vec<McpEffect> {
        let effects = update(&mut self.state, input, self.now);
        for effect in &effects {
            if let McpEffect::ReadTools { name, turn, own } = effect {
                assert_eq!(name, "books");
                self.turn = *turn;
                self.asked_own = *own;
            }
        }
        effects
    }

    fn key(&mut self, key: McpKey) -> Vec<McpEffect> {
        self.input(McpInput::Key(key))
    }

    fn action(&mut self, action: McpAction) -> Vec<McpEffect> {
        self.key(McpKey::Action(action))
    }

    fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            assert!(self.key(McpKey::Char(c)).is_empty());
        }
    }

    fn tested(&mut self, names: &[&str]) {
        let tools: Vec<_> = names
            .iter()
            .map(
                |name| json!({"name":name,"description":format!("\n    What {name}\n    does.\n")}),
            )
            .collect();
        let result = serde_json::from_value(json!({"ok":true,"tools":tools,"oauth_needed":false}));
        let effects = self.input(McpInput::Tested {
            name: "books".into(),
            result: Ok(result.unwrap()),
        });
        assert!(matches!(effects.as_slice(), [McpEffect::ReadTools { .. }]));
        self.answer_read();
    }

    /// Hermes answers the read that was asked for last, with the configuration it holds.
    fn answer_read(&mut self) -> Vec<McpEffect> {
        let result = Ok(self.servers());
        self.answer_read_with(result)
    }

    fn answer_read_with(
        &mut self,
        result: Result<Vec<McpServerSummary>, Failure>,
    ) -> Vec<McpEffect> {
        let turn = self.turn;
        let own = self.own.clone().filter(|_| self.asked_own);
        self.input(McpInput::ToolsRead {
            name: "books".into(),
            turn,
            own,
            result,
        })
    }

    fn answer_save(&mut self, result: Result<(), Failure>) -> Vec<McpEffect> {
        self.input(McpInput::ToolsSaved {
            name: "books".into(),
            result,
        })
    }

    /// Switch the tools one by one, each found by its name.
    fn switch(&mut self, names: &[&str]) {
        for name in names {
            self.key(McpKey::Home);
            for _ in 0..self.at(name) {
                self.key(McpKey::Down);
            }
            assert!(
                self.key(McpKey::Char(' ')).is_empty(),
                "nothing is sent yet"
            );
        }
    }

    fn at(&self, name: &str) -> usize {
        let page = view(&self.state, self.now).page.expect("the page is open");
        page.rows.iter().position(|row| row.name == name).unwrap()
    }

    /// Ctrl+S and the read before the save. What it returns is what is sent next.
    fn save(&mut self) -> Vec<McpEffect> {
        let effects = self.action(McpAction::Save);
        assert!(
            matches!(effects.as_slice(), [McpEffect::ReadTools { .. }]),
            "a save reads first: {effects:?}"
        );
        self.answer_read()
    }

    /// Hermes takes the save and holds what was sent.
    fn takes(&mut self, lists: &ToolLists) {
        self.tools = held(lists);
        let effects = self.answer_save(Ok(()));
        assert!(matches!(effects.as_slice(), [McpEffect::ReadTools { .. }]));
        assert!(!self.text().contains("Saved"), "not before it is read back");
        assert!(self.answer_read().is_empty());
    }

    fn text(&self) -> String {
        view(&self.state, self.now).text_lines().join("\n")
    }

    fn has(&self, expected: &str) {
        let text = self.text();
        assert!(text.contains(expected), "missing {expected:?} in\n{text}");
    }

    fn marks(&self) -> Vec<(String, ToolMark)> {
        let page = view(&self.state, self.now).page.expect("the page is open");
        page.rows
            .into_iter()
            .map(|row| (row.name, row.mark))
            .collect()
    }

    fn mark(&self, name: &str) -> ToolMark {
        let marks = self.marks();
        marks.iter().find(|(row, _)| row == name).unwrap().1
    }

    fn counts(&self) -> String {
        view(&self.state, self.now).page.unwrap().counts
    }
}

fn held(lists: &ToolLists) -> Value {
    match (&lists.include, &lists.exclude) {
        (Some(names), _) => json!({ "include": names }),
        (_, Some(names)) => json!({ "exclude": names }),
        _ => Value::Null,
    }
}

fn sent(effects: &[McpEffect]) -> ToolLists {
    match effects {
        [McpEffect::SaveTools { name, lists }] if name == "books" => lists.clone(),
        other => panic!("expected one save, got {other:?}"),
    }
}

fn include(names: &[&str]) -> ToolLists {
    ToolLists {
        include: Some(names.iter().map(|name| (*name).into()).collect()),
        exclude: None,
    }
}

fn exclude(names: &[&str]) -> ToolLists {
    ToolLists {
        include: None,
        exclude: Some(names.iter().map(|name| (*name).into()).collect()),
    }
}

fn http(status: u16, detail: Option<&str>) -> Failure {
    Failure::Http {
        status,
        detail: detail.map(str::to_owned),
    }
}

#[test]
fn without_a_test_the_page_offers_one_and_lists_no_tool() {
    let mut screen = Screen::list(json!({"exclude":["delete_book"]}), json!({}));
    let effects = screen.key(McpKey::Enter);
    assert!(matches!(effects.as_slice(), [McpEffect::ReadTools { .. }]));
    screen.answer_read();
    let page = view(&screen.state, screen.now).page.unwrap();
    assert!(page.rows.is_empty());
    screen.has("Ctrl+T");
    screen.has("also those that the filter keeps off");
    screen.has("Tool filter: all except: delete_book");
    assert!(matches!(
        screen.key(McpKey::Enter).as_slice(),
        [McpEffect::Test { name }] if name == "books"
    ));
    screen.has("Asking books for its tools");
    screen.input(McpInput::Tested {
        name: "books".into(),
        result: Err(Failure::Unknown),
    });
    assert!(
        view(&screen.state, screen.now)
            .page
            .unwrap()
            .rows
            .is_empty()
    );
    screen.has("Ctrl+T tries again");
}

#[test]
fn the_list_has_every_tool_also_those_that_are_off_and_can_be_filtered() {
    let names: Vec<_> = (0..200).map(|n| format!("tool_{n:03}")).collect();
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    let mut screen = Screen::page_of(json!({"include":["tool_007","tool_199"]}), &names);
    assert_eq!(screen.marks().len(), 200);
    assert_eq!(screen.mark("tool_007"), ToolMark::On);
    assert_eq!(screen.mark("tool_008"), ToolMark::Off);
    assert_eq!(screen.counts(), "2 of 200 tools on");
    screen.key(McpKey::End);
    screen.has("tool_199: What tool_199 does.");
    screen.type_text("tool_19");
    assert_eq!(screen.marks().len(), 10);
    // Letters and a space belong to the filter now; the other key still switches.
    screen.type_text(" 199");
    assert_eq!(screen.marks(), [("tool_199".to_owned(), ToolMark::On)]);
    screen.has("Ctrl+E on/off");
    assert!(screen.action(McpAction::Toggle).is_empty());
    assert_eq!(screen.mark("tool_199"), ToolMark::TurnsOff);
    assert!(screen.key(McpKey::Esc).is_empty());
    assert_eq!(screen.marks().len(), 200);
    screen.has("Space on/off");
    // The cursor is still on the tool it was on.
    screen.has("tool_199: What tool_199 does.");
}

#[test]
fn nothing_is_sent_before_the_save_and_the_header_counts() {
    let mut screen = Screen::page(Value::Null);
    assert_eq!(screen.counts(), "5 of 5 tools on");
    assert!(!screen.text().contains("Ctrl+S save"));
    screen.switch(&["delete_book", "delete_shelf"]);
    assert_eq!(screen.counts(), "5 → 3 of 5 tools on · 2 changes wait");
    assert_eq!(screen.mark("delete_book"), ToolMark::TurnsOff);
    screen.switch(&["delete_shelf"]);
    assert_eq!(screen.counts(), "5 → 4 of 5 tools on · 1 change waits");
    screen.switch(&["delete_shelf"]);
    let effects = screen.save();
    let lists = sent(&effects);
    assert_eq!(lists, exclude(&["delete_book", "delete_shelf"]));
    assert!(screen.key(McpKey::Char(' ')).is_empty());
    assert!(
        screen.action(McpAction::Save).is_empty(),
        "one save at a time"
    );
    screen.takes(&lists);
    screen.has("Saved for new sessions. This one uses it after Ctrl+Y.");
    assert_eq!(screen.text().matches("Saved").count(), 1, "it is said once");
    assert_eq!(screen.counts(), "3 of 5 tools on");
    assert!(matches!(
        screen.action(McpAction::Apply).as_slice(),
        [McpEffect::Reload { confirm: false, .. }]
    ));
}

#[test]
fn a_saved_tool_is_switched_on_again_and_the_filter_goes() {
    let mut screen = Screen::page(json!({"exclude":["delete_book"]}));
    screen.switch(&["delete_book"]);
    assert_eq!(screen.mark("delete_book"), ToolMark::TurnsOn);
    let effects = screen.save();
    let lists = sent(&effects);
    assert_eq!(lists, ToolLists::default());
    screen.takes(&lists);
    assert_eq!(screen.mark("delete_book"), ToolMark::On);
}

#[test]
fn an_include_list_stays_one_and_a_text_is_a_list_of_one() {
    let mut screen = Screen::page(json!({"include":"add_book"}));
    assert_eq!(screen.counts(), "1 of 5 tools on");
    screen.switch(&["find_book"]);
    let effects = screen.save();
    assert_eq!(sent(&effects), include(&["add_book", "find_book"]));
}

#[test]
fn leaving_with_changes_asks_first() {
    let mut screen = Screen::page(Value::Null);
    screen.switch(&["delete_book"]);
    assert!(screen.key(McpKey::Esc).is_empty());
    screen.has("1 change is not saved: delete_book off. Leave without saving?");
    assert!(screen.key(McpKey::Char('x')).is_empty());
    screen.key(McpKey::Char('n'));
    assert_eq!(screen.mark("delete_book"), ToolMark::TurnsOff);
    // The key that closes the whole screen asks too, and a second one is a yes.
    assert!(screen.input(McpInput::Close).is_empty());
    screen.has("Leave without saving?");
    assert!(screen.state.is_open());
    screen.key(McpKey::Esc);
    screen.input(McpInput::Close);
    let effects = screen.input(McpInput::Close);
    assert!(effects.iter().any(|e| matches!(e, McpEffect::Close)));

    let mut screen = Screen::page(Value::Null);
    screen.switch(&["delete_book"]);
    screen.key(McpKey::Esc);
    assert!(screen.key(McpKey::Char('y')).is_empty());
    assert!(view(&screen.state, screen.now).page.is_none());
    assert!(screen.state.is_open());

    let mut screen = Screen::page(Value::Null);
    screen.key(McpKey::Esc);
    assert!(view(&screen.state, screen.now).page.is_none());
}

#[test]
fn an_entry_that_stays_is_shown_and_never_lost() {
    let filter = json!({"exclude":["old_tool","delete_*"]});
    let mut screen = Screen::page(filter);
    assert_eq!(screen.counts(), "3 of 5 tools on");
    assert_eq!(screen.mark("old_tool"), ToolMark::Kept);
    assert_eq!(screen.mark("delete_*"), ToolMark::Kept);
    screen.has("this server has no tool with that name");
    screen.has("a pattern: 2 tools off");
    screen.switch(&["delete_book"]);
    assert_eq!(screen.mark("delete_book"), ToolMark::Off);
    screen.has("delete_book stays off: the pattern delete_* decides.");
    screen.switch(&["delete_*"]);
    screen.has("delete_* stays in the filter as it is.");
    assert!(screen.action(McpAction::Save).is_empty());
    screen.has("There is no change to save.");
    screen.switch(&["add_book"]);
    let effects = screen.save();
    assert_eq!(
        sent(&effects),
        exclude(&["old_tool", "delete_*", "add_book"])
    );
}

#[test]
fn all_on_and_all_off_keep_what_has_to_stay() {
    // Nothing has to stay: all off is an empty list, and that is asked.
    let mut screen = Screen::page(json!({"exclude":["add_book"]}));
    screen.action(McpAction::ToggleAll);
    assert_eq!(screen.counts(), "4 → 5 of 5 tools on · 1 change waits");
    screen.action(McpAction::ToggleAll);
    assert_eq!(screen.counts(), "4 → 0 of 5 tools on · 4 changes wait");
    assert!(screen.save().is_empty());
    screen.has("This switches off all 5 tools of books.");
    screen.key(McpKey::Char('n'));
    screen.has("Nothing was saved.");
    assert_eq!(screen.counts(), "4 → 0 of 5 tools on · 4 changes wait");
    assert!(screen.save().is_empty());
    assert!(matches!(
        screen.key(McpKey::Char('y')).as_slice(),
        [McpEffect::ReadTools { .. }]
    ));
    let effects = screen.answer_read();
    let lists = sent(&effects);
    assert_eq!(lists, include(&[]));
    screen.takes(&lists);
    assert_eq!(screen.counts(), "0 of 5 tools on");

    // A pattern has to stay: every name is switched next to it, and the screen says what it decides.
    let mut screen = Screen::page(json!({"include":["find_*"]}));
    screen.action(McpAction::ToggleAll);
    let effects = screen.save();
    let lists = sent(&effects);
    assert_eq!(
        lists,
        include(&[
            "find_*",
            "add_book",
            "delete_book",
            "delete_shelf",
            "list_books"
        ])
    );
    screen.takes(&lists);
    screen.action(McpAction::ToggleAll);
    screen.has("A pattern keeps find_book on.");
    assert_eq!(screen.counts(), "5 → 1 of 5 tools on · 4 changes wait");
    let effects = screen.save();
    assert_eq!(sent(&effects), include(&["find_*"]));
}

#[test]
fn a_filter_that_somebody_else_changed_is_not_overwritten_without_a_yes() {
    let mut screen = Screen::page(Value::Null);
    screen.switch(&["add_book"]);
    screen.tools = json!({"exclude":["find_book","old_*"]});
    assert!(screen.save().is_empty(), "a question comes first");
    screen.has("Somebody else changed this filter");
    screen.has("all except: find_book, old_*");
    screen.has("add_book off");
    assert!(screen.key(McpKey::Char('n')).is_empty());
    screen.has("Your changes are still here.");
    assert_eq!(screen.mark("find_book"), ToolMark::Off);
    assert_eq!(screen.mark("add_book"), ToolMark::TurnsOff);
    // The yes is about the filter that was shown. A new one is asked about again.
    screen.tools = json!({"exclude":["old_*"]});
    assert!(screen.save().is_empty());
    screen.has("Somebody else changed this filter");
    assert_eq!(screen.key(McpKey::Char('y')).len(), 1);
    screen.tools = json!({"exclude":["old_*","list_books"]});
    assert!(screen.answer_read().is_empty());
    screen.has("all except: old_*, list_books");
    assert_eq!(screen.key(McpKey::Char('y')).len(), 1);
    let effects = screen.answer_read();
    assert_eq!(
        sent(&effects),
        exclude(&["old_*", "list_books", "add_book"])
    );
}

#[test]
fn a_change_that_is_there_already_or_that_a_pattern_took_over_sends_nothing() {
    let mut screen = Screen::page(Value::Null);
    screen.switch(&["add_book"]);
    screen.tools = json!({"exclude":["add_book"]});
    assert!(screen.save().is_empty());
    screen.has("it has your changes already. Nothing was sent.");
    assert_eq!(screen.counts(), "4 of 5 tools on");

    let mut screen = Screen::page(json!({"exclude":["add_book"]}));
    screen.switch(&["add_book"]);
    screen.tools = json!({"exclude":["add_*"]});
    assert!(screen.save().is_empty());
    screen.has("A pattern now decides add_book. Nothing was sent.");
    assert_eq!(screen.mark("add_book"), ToolMark::Off);
}

#[test]
fn entries_that_a_save_cannot_carry_over_are_named_first() {
    // Hermes judges by the include list alone, so what stands in the other list is off or on by it.
    let mut screen =
        Screen::page(json!({"include":["add_book","find_*"],"exclude":["find_*","list_books"]}));
    assert_eq!(screen.counts(), "2 of 5 tools on");
    assert_eq!(screen.mark("find_book"), ToolMark::On);
    assert_eq!(screen.mark("find_*"), ToolMark::Kept);
    screen.has("ignores its exclude list");
    screen.switch(&["delete_book"]);
    assert!(screen.save().is_empty());
    screen.has("A save takes these entries out for good: find_*, list_books.");
    assert_eq!(screen.key(McpKey::Char('y')).len(), 1);
    let effects = screen.answer_read();
    let lists = sent(&effects);
    assert_eq!(lists, include(&["add_book", "find_*", "delete_book"]));
    screen.takes(&lists);
    screen.has("Saved for new sessions.");
    assert_eq!(screen.counts(), "3 of 5 tools on");
}

#[test]
fn a_refusal_keeps_the_choices_and_shows_what_hermes_said() {
    for (failure, expected) in [
        (
            http(409, Some("Cannot save tools: this install is managed.")),
            "Hermes says: Cannot save tools: this install is managed.",
        ),
        (
            http(404, Some("Server 'books' not found")),
            "Hermes says: Server 'books' not found",
        ),
        (
            http(400, Some("include must not be empty")),
            "Hermes says: include must not be empty",
        ),
        (
            http(405, Some("Method Not Allowed")),
            "This Hermes is too old",
        ),
        (http(404, None), "This Hermes is too old"),
        (http(422, None), "Hermes's web interface failed (HTTP 422)."),
        (
            Failure::NotSent("closed".into()),
            "Could not reach Hermes's web interface.",
        ),
    ] {
        let mut screen = Screen::page(Value::Null);
        screen.switch(&["add_book"]);
        sent(&screen.save());
        assert!(screen.answer_save(Err(failure)).is_empty());
        screen.has(expected);
        screen.has("Your changes are still here.");
        assert_eq!(screen.mark("add_book"), ToolMark::TurnsOff);
        assert!(!screen.state.pending_changes());
        sent(&screen.save());
    }
}

#[test]
fn an_unknown_outcome_is_read_and_never_sent_twice() {
    for (landed, failure) in [
        (true, Failure::Unknown),
        (false, Failure::BadReply),
        (true, http(502, None)),
        (false, http(500, None)),
    ] {
        let mut screen = Screen::page(Value::Null);
        screen.switch(&["add_book"]);
        let effects = screen.save();
        if landed {
            screen.tools = held(&sent(&effects));
        }
        let effects = screen.answer_save(Err(failure));
        assert!(matches!(effects.as_slice(), [McpEffect::ReadTools { .. }]));
        // The read fails too: only the person's key or a new connection asks again.
        assert!(screen.answer_read_with(Err(Failure::Unknown)).is_empty());
        screen.has("Hermes did not confirm the save. Ctrl+R");
        let effects = screen.action(McpAction::Save);
        assert!(matches!(effects.as_slice(), [McpEffect::ReadTools { .. }]));
        assert!(screen.answer_read().is_empty());
        if landed {
            screen.has("Saved for new sessions.");
            assert_eq!(screen.counts(), "4 of 5 tools on");
        } else {
            screen.has("its list does not show it");
            assert_eq!(screen.mark("add_book"), ToolMark::TurnsOff);
        }
        assert_eq!(screen.state.pending_changes(), landed);
    }
}

#[test]
fn saved_is_said_only_for_what_hermes_shows_afterwards() {
    let mut screen = Screen::page(json!({"include":["add_book"]}));
    screen.switch(&["find_book"]);
    sent(&screen.save());
    // An administrator's filter stays in force although Hermes took the save.
    assert_eq!(screen.answer_save(Ok(())).len(), 1);
    screen.answer_read();
    screen.has("Hermes saved it, but uses another filter, probably one set by an administrator.");
    assert!(!screen.text().contains("Saved"));
    assert_eq!(screen.mark("find_book"), ToolMark::Off);
    assert_eq!(screen.counts(), "1 of 5 tools on");

    let mut screen = Screen::page(Value::Null);
    screen.switch(&["add_book"]);
    let effects = screen.save();
    screen.tools = held(&sent(&effects));
    screen.answer_save(Ok(()));
    screen.answer_read_with(Err(Failure::Unknown));
    screen.has("could not be read back. Ctrl+R");
    assert!(!screen.text().contains("Saved"));
    screen.input(McpInput::Connection { connected: false });
    let effects = screen.input(McpInput::Connection { connected: true });
    assert!(
        effects
            .iter()
            .any(|e| matches!(e, McpEffect::ReadTools { .. }))
    );
    screen.answer_read();
    screen.has("Saved for new sessions.");
    assert_eq!(screen.counts(), "4 of 5 tools on");
}

#[test]
fn a_save_that_cannot_read_first_sends_nothing() {
    let mut screen = Screen::page(Value::Null);
    screen.switch(&["add_book"]);
    assert_eq!(screen.action(McpAction::Save).len(), 1);
    assert!(screen.answer_read_with(Err(Failure::Unknown)).is_empty());
    screen.has("Nothing was saved, because the filter could not be read again");
    assert_eq!(screen.mark("add_book"), ToolMark::TurnsOff);

    // A late answer after the person cancelled sends nothing either.
    assert_eq!(screen.action(McpAction::Save).len(), 1);
    screen.key(McpKey::Esc);
    assert!(screen.answer_read().is_empty());
    assert_eq!(screen.mark("add_book"), ToolMark::TurnsOff);

    screen.input(McpInput::Connection { connected: false });
    assert!(screen.action(McpAction::Save).is_empty());
    screen.has("Your changes are still here.");
}

#[test]
fn a_filter_under_the_one_of_an_administrator_keeps_every_entry() {
    let pinned = json!({"include":["add_book"]});
    let cases = [
        (
            json!({"include":["find_book","read_*"]}),
            include(&["find_book", "read_*", "delete_book"]),
        ),
        (
            json!({"exclude":["delete_book","old_*"],"note":1}),
            exclude(&["old_*"]),
        ),
        // The administrator's names do not get into the file of the person.
        (Value::Null, ToolLists::default()),
    ];
    for (own, expected) in cases {
        let mut screen = Screen::page(pinned.clone());
        screen.own = Some(own);
        screen.switch(&["delete_book"]);
        let effects = screen.save();
        assert!(screen.asked_own, "a save looks at the file too");
        assert_eq!(sent(&effects), expected);
        assert_eq!(screen.answer_save(Ok(())).len(), 1);
        assert!(!screen.asked_own);
        screen.answer_read();
        screen.has("Hermes saved it, but uses another filter");
        assert_eq!(screen.mark("delete_book"), ToolMark::Off);
    }

    // What the own filter cannot keep is asked, and a yes counts for that filter only.
    let mut screen = Screen::page(pinned.clone());
    screen.own = Some(json!({"include":["find_book"],"exclude":["read_*"]}));
    screen.switch(&["delete_book"]);
    assert!(screen.save().is_empty());
    screen.has("A save takes these entries out for good: read_*.");
    screen.own = Some(json!({"include":["find_book"],"exclude":["read_*","lend_*"]}));
    screen.key(McpKey::Char('y'));
    assert!(screen.answer_read().is_empty());
    screen.has("A save takes these entries out for good: read_*, lend_*.");
    screen.key(McpKey::Char('y'));
    let effects = screen.answer_read();
    assert_eq!(sent(&effects), include(&["find_book", "delete_book"]));

    // An older gateway has no such view of the file.
    let mut screen = Screen::page(pinned);
    screen.switch(&["delete_book"]);
    let effects = screen.save();
    assert_eq!(sent(&effects), include(&["add_book", "delete_book"]));
}

#[test]
fn the_line_of_an_earlier_save_waits_for_the_newer_one() {
    let earlier = |screen: &Screen| view(&screen.state, screen.now).pending_line.is_some();
    let mut screen = Screen::page(Value::Null);
    screen.switch(&["add_book"]);
    let lists = sent(&screen.save());
    screen.takes(&lists);
    screen.has("Saved for new sessions. This one uses it after Ctrl+Y.");

    // A switch waits, then its save runs, and the connection breaks before Hermes has it.
    screen.switch(&["find_book"]);
    assert!(!earlier(&screen));
    let effects = screen.save();
    sent(&effects);
    assert!(!earlier(&screen));
    screen.answer_save(Err(Failure::Unknown));
    assert!(!earlier(&screen));
    screen.answer_read_with(Err(Failure::Unknown));
    screen.has("Hermes did not confirm the save.");
    assert!(!earlier(&screen));
    screen.action(McpAction::Reload);
    screen.answer_read();
    screen.has("Hermes did not confirm the save, and its list does not show it.");
    assert!(!earlier(&screen));

    // Back to what is in force: nothing waits, and the earlier save is still to be applied.
    screen.switch(&["find_book"]);
    assert!(earlier(&screen));

    // Hermes took it, but the filter could not be read back.
    screen.switch(&["find_book"]);
    sent(&screen.save());
    screen.answer_save(Ok(()));
    screen.answer_read_with(Err(Failure::Unknown));
    screen.has("Hermes took the save, but the filter could not be read back.");
    assert!(!earlier(&screen));

    // The list of servers shows it as before.
    screen.key(McpKey::Esc);
    screen.key(McpKey::Char('y'));
    assert!(view(&screen.state, screen.now).page.is_none());
    assert!(earlier(&screen));
}

#[test]
fn a_tool_that_the_server_lost_takes_its_change_with_it() {
    let mut screen = Screen::page(Value::Null);
    screen.switch(&["add_book", "find_book"]);
    assert_eq!(screen.action(McpAction::Test).len(), 1);
    screen.tested(&["find_book", "lend_book"]);
    assert_eq!(screen.counts(), "2 → 1 of 2 tools on · 1 change waits");
    screen.has("no longer has add_book");
}

#[test]
fn the_tools_of_a_plugin_server_are_switched_the_same_way() {
    let mut screen = Screen::list(Value::Null, json!({"source":"plugin","plugin":"shelf"}));
    assert!(matches!(
        screen.action(McpAction::Toggle).as_slice(),
        [McpEffect::SetEnabled { name, enabled: false }] if name == "books"
    ));
    screen.input(McpInput::Toggled {
        name: "books".into(),
        result: Err(http(409, Some("books is pinned by an administrator."))),
    });
    screen.has("Hermes refused: books is pinned by an administrator.");
    let label = &view(&screen.state, screen.now).rows[0].label;
    assert_eq!(label, "plugin shelf · status unknown");
    screen.key(McpKey::Enter);
    screen.answer_read();
    screen.action(McpAction::Test);
    screen.tested(&BOOKS);
    screen.has("from plugin shelf");
    screen.switch(&["add_book"]);
    let effects = screen.save();
    assert_eq!(sent(&effects), exclude(&["add_book"]));
}

#[test]
fn a_space_in_the_list_of_servers_goes_into_the_filter() {
    let mut screen = Screen::list(Value::Null, json!({}));
    screen.type_text("books stdio");
    assert_eq!(view(&screen.state, screen.now).filter, "books stdio");
    assert_eq!(view(&screen.state, screen.now).rows.len(), 1);
}

#[test]
fn an_empty_catalogue_has_no_tab_and_no_text() {
    let mut screen = Screen::list(Value::Null, json!({}));
    let reopened = screen.input(McpInput::Open {
        open: McpOpen::Tab(McpTab::Servers),
        profile_name: "fixture".into(),
        connected: true,
        over_ssh: false,
        foreground: None,
    });
    assert!(reopened.iter().any(|e| matches!(e, McpEffect::LoadCatalog)));
    screen.input(McpInput::CatalogLoaded(Ok(vec![])));
    screen.input(McpInput::ListLoaded(Ok(vec![])));
    let text = screen.text().to_lowercase();
    assert!(!text.contains("catalogue"), "{text}");
    screen.has("Ctrl+N adds one.");
    assert!(screen.action(McpAction::NextTab).is_empty());
    assert_eq!(view(&screen.state, screen.now).tab, McpTab::Servers);

    // Asked for by name, it says that there is none.
    screen.input(McpInput::Open {
        open: McpOpen::Tab(McpTab::Catalogue),
        profile_name: "fixture".into(),
        connected: true,
        over_ssh: false,
        foreground: None,
    });
    screen.input(McpInput::CatalogLoaded(Ok(vec![])));
    assert_eq!(view(&screen.state, screen.now).tab, McpTab::Servers);
    screen.has("This Hermes has no catalogue of MCP servers.");
}

#[test]
fn tab_moves_between_the_fields_of_a_new_server() {
    let mut screen = Screen::list(Value::Null, json!({}));
    screen.action(McpAction::Add);
    let focus = |screen: &Screen| {
        let card = view(&screen.state, screen.now).card.unwrap();
        card.fields.iter().position(|field| field.focused).unwrap()
    };
    let first = focus(&screen);
    screen.action(McpAction::NextTab);
    assert_eq!(focus(&screen), first + 1);
    screen.action(McpAction::PrevTab);
    assert_eq!(focus(&screen), first);
}
