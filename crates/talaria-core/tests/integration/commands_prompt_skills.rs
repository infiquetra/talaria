//! Skill names in the middle of a prompt: where a list may open, which names load a skill, and
//! what Hermes's answer becomes.

use serde_json::{Value, json};
use talaria_core::commands::prompt_skills::{BoundSkill, PromptSkills, word_at};
use talaria_core::commands::skill_message::{self, NotLoaded};

fn word(text: &str) -> Option<&str> {
    word_at(text, text.len()).map(|range| &text[range])
}

#[test]
fn a_word_opens_after_a_space_or_at_the_start_of_a_line() {
    assert_eq!(word("look at this with /rev"), Some("/rev"));
    assert_eq!(word("look at this\n/rev"), Some("/rev"));
    assert_eq!(word("看看 這個\u{3000}/審"), Some("/審"));
    assert_eq!(word("tabs\t/gif-search_2"), Some("/gif-search_2"));
}

#[test]
fn a_path_a_number_an_address_and_a_command_open_nothing() {
    for text in [
        "/rev",
        "see /",
        "src/main",
        "see ./src",
        "in /usr/bin",
        "in /usr/",
        "and/or",
        "about 1/2",
        "on 12/24",
        "about /2",
        "https://example.com/rev",
        "http:/rev",
        "(/rev",
        "\"/rev",
        "//rev",
        "!ls /rev",
        "/btw look at /rev",
        "/btw look\nat /rev",
    ] {
        assert_eq!(word(text), None, "{text:?}");
    }
    assert_eq!(word("in /u"), Some("/u"), "the start of a path is a word");
}

#[test]
fn code_opens_nothing_also_before_its_closing_backtick() {
    for text in [
        "run `ls /rev",
        "run ``ls ` /rev",
        "```\ncd /rev",
        "```sh\n\ncd /rev",
        "a ```x``` b `c /rev",
    ] {
        assert_eq!(word(text), None, "{text:?}");
    }
    for text in [
        "run `ls` with /rev",
        "```\ncd /tmp\n```\nand /rev",
        "a stray ` here\n\nand then /rev",
    ] {
        assert_eq!(word(text), Some("/rev"), "{text:?}");
    }
}

#[test]
fn the_caret_has_to_stand_at_the_end_of_the_word() {
    let text = "with /review, please";
    let end = "with /review".len();
    assert_eq!(word_at(text, end), Some(5..end));
    assert_eq!(word_at(text, end - 2), None);
    assert_eq!(word_at(text, end + 1), None);
    assert_eq!(word_at("with /usr/bin", "with /usr".len()), None);
    assert_eq!(word_at("é", 1), None, "a caret inside a character");
}

fn chosen(text: &str, caret: usize, start: usize, name: &str) -> PromptSkills {
    let mut skills = PromptSkills::default();
    skills.edited(text, caret);
    skills.choose(start..caret, name, &format!("{name} "));
    skills
}

fn at(range: std::ops::Range<usize>, name: &str) -> BoundSkill {
    BoundSkill {
        range,
        name: name.into(),
    }
}

#[test]
fn a_chosen_name_keeps_its_place_while_the_text_around_it_changes() {
    let mut skills = chosen("看 with /rev", "看 with /rev".len(), 9, "/review");
    let text = "看 with /review ";
    assert_eq!(skills.live(), [at(9..16, "/review")]);
    // Typed behind it.
    skills.edited("看 with /review now", "看 with /review now".len());
    assert_eq!(skills.live(), [at(9..16, "/review")]);
    // Typed in front of it.
    skills.edited("看看 with /review now", "看看".len());
    assert_eq!(skills.live(), [at(12..19, "/review")]);
    // Deleted in front of it.
    skills.edited(" with /review now", 0);
    assert_eq!(skills.live(), [at(6..13, "/review")]);
    assert_eq!(
        skills.sent_with(" with /review now"),
        [at(6..13, "/review")]
    );
    assert!(skills.sent_with(text).is_empty(), "another text");
}

#[test]
fn a_changed_or_deleted_name_loads_nothing() {
    let text = "use /review now";
    for (after, caret) in [
        ("use /revie now", 10),
        ("use /reviews now", 12),
        ("use x/review now", 5),
        ("use /review/x now", 13),
        ("use  now", 4),
        ("", 0),
    ] {
        let mut skills = chosen("use /rev", 8, 4, "/review");
        skills.edited(text, text.len());
        assert_eq!(skills.live().len(), 1);
        skills.edited(after, caret);
        assert!(skills.live().is_empty(), "{after:?}");
        // Typing the name again by hand does not choose it.
        skills.edited(text, 11);
        assert!(skills.live().is_empty(), "{after:?}");
    }
    let mut skills = chosen("use /rev", 8, 4, "/review");
    skills.edited("use /review: now", 16);
    assert_eq!(skills.live().len(), 1, "a colon ends the name");
}

#[test]
fn a_name_typed_or_pasted_is_plain_text() {
    let mut skills = PromptSkills::default();
    skills.edited("use /review now", 15);
    assert!(skills.live().is_empty());
    skills.loaded("another /review", 15);
    assert!(skills.live().is_empty());
}

#[test]
fn a_draft_that_becomes_a_command_loads_only_what_the_command_loads() {
    let mut skills = chosen("x /rev", 6, 2, "/review");
    skills.edited("/btw x /review ", 5);
    assert!(skills.live().is_empty(), "the command owns the line");
    skills.edited("x /review ", 0);
    assert_eq!(skills.live().len(), 1);
    skills.edited("!x /review ", 1);
    assert!(skills.live().is_empty(), "a shell command");
    skills.edited("/review ", 0);
    assert!(skills.live().is_empty(), "runs as at the start of a line");
    skills.edited("/review /pl", 11);
    skills.choose(8..11, "/plan", "/plan ");
    assert_eq!(skills.live().len(), 2, "both names were chosen");
}

#[test]
fn a_prompt_that_comes_back_has_its_skills_again() {
    let mut skills = chosen("use /rev", 8, 4, "/review");
    let text = "use /review";
    let sent = skills.sent_with(text);
    assert_eq!(sent, [at(4..11, "/review")]);
    skills.remember(text, sent);
    skills.edited("", 0);
    skills.loaded(text, text.len());
    assert_eq!(skills.live(), [at(4..11, "/review")]);
    // The same words typed by hand and sent are the latest ones.
    skills.remember(text, Vec::new());
    skills.edited("", 0);
    skills.loaded(text, text.len());
    assert!(skills.live().is_empty());
}

const ONE: &str = "[IMPORTANT: The user has invoked the \"review\" skill, indicating they want you to follow its instructions. The full skill content is loaded below.]\n\n# Review\nThe user has provided the following instruction alongside the skill invocation: quoted\n\n[Skill directory: /x]\n\nThe user has provided the following instruction alongside the skill invocation: ";

fn one(prompt: &str) -> Value {
    json!({"type": "skill", "name": "review", "message": format!("{ONE}{prompt}")})
}

fn several(prompt: &str) -> Value {
    json!({"type": "skill", "name": "review, plan", "message": format!(
        "[IMPORTANT: The user has invoked the \"/review /plan\" stacked skill bundle, loading 2 skills together. Treat every skill below as active guidance for this turn.]\n\nSkills loaded: review, plan\n\nUser instruction: {prompt}\n\n[Loaded as part of the stacked skill invocation \"review\".]\n\n# Review\n\n[Loaded as part of the stacked skill invocation \"plan\".]\n\n# Plan"
    )})
}

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn the_line_names_the_skills_in_front_of_the_whole_prompt() {
    assert_eq!(
        skill_message::request(&names(&["/review"]), "look — with /review\n  now "),
        "/review look — with /review\n  now"
    );
    assert_eq!(
        skill_message::request(&names(&["/review", "/plan"]), "a /review b /plan"),
        "/review /plan a /review b /plan"
    );
    // Hermes would take a leading name for one more skill and drop it from the words.
    assert_eq!(
        skill_message::request(&names(&["/review"]), " /review it"),
        "/review Request: /review it"
    );
}

#[test]
fn the_message_holds_the_skill_and_the_words_as_typed() {
    let review = names(&["/review"]);
    let typed = "  look — with /review\n  now  ";
    let sent = skill_message::message(&one(typed.trim()), &review, typed).expect("loaded");
    assert_eq!(sent, format!("{ONE}{typed}"));
    let guarded = one("Request: /review it");
    assert_eq!(
        skill_message::message(&guarded, &review, " /review it").expect("loaded"),
        format!("{ONE} /review it")
    );
    let both = names(&["/review", "/plan"]);
    let typed = "use /review and /plan\n\nhere";
    let sent = skill_message::message(&several(typed), &both, typed).expect("loaded");
    assert!(sent.contains(&format!("User instruction: {typed}\n\n[Loaded")));
    assert!(sent.ends_with("# Plan"));
}

#[test]
fn an_answer_without_the_skill_or_the_words_is_not_sent() {
    let review = names(&["/review"]);
    assert_eq!(
        skill_message::message(
            &json!({"type": "exec", "output": "/review was removed."}),
            &review,
            "x /review"
        ),
        Err(NotLoaded::Said("/review was removed.".into()))
    );
    assert_eq!(
        skill_message::message(&json!({}), &review, "x /review"),
        Err(NotLoaded::Unknown)
    );
    assert_eq!(
        skill_message::message(&one("other words"), &review, "x /review"),
        Err(NotLoaded::Unknown)
    );
    let three = names(&["/review", "/plan", "/gone"]);
    let mut reply = several("x /review /plan /gone");
    reply["notice"] = json!("Skipped missing: gone");
    assert_eq!(
        skill_message::message(&reply, &three, "x /review /plan /gone"),
        Err(NotLoaded::Missing("Skipped missing: gone".into()))
    );
}

#[test]
fn a_sent_message_reads_back_as_the_words_and_the_skills() {
    let typed = "look — with /review\nnow";
    let sent = format!("{ONE}{typed}");
    let read = skill_message::read(&sent).expect("a skill message");
    assert_eq!(
        (read.names.as_slice(), read.typed),
        (["/review"].as_slice(), typed)
    );
    let typed = "a /plan then /review";
    let sent = several(typed)["message"].as_str().expect("text").to_owned();
    let read = skill_message::read(&sent).expect("a skill message");
    assert_eq!(read.names, ["/review", "/plan"]);
    assert_eq!(read.typed, typed);
    // From the start of the line the words do not name the skill: the row stays as it was.
    assert_eq!(skill_message::read(&format!("{ONE}look at this")), None);
    assert_eq!(skill_message::read("look at this with /review"), None);
}

#[test]
fn a_replayed_row_loses_only_the_name_hermes_put_in_front() {
    assert_eq!(
        skill_message::replayed("/review look at this with /review"),
        Some("look at this with /review")
    );
    assert_eq!(
        skill_message::replayed("/review /plan a /plan then /review"),
        Some("a /plan then /review")
    );
    assert_eq!(skill_message::replayed("/review look at this"), None);
    assert_eq!(skill_message::replayed("look at /review"), None);
}

#[test]
fn a_prompt_known_only_from_its_message_gets_its_skills_too() {
    let typed = "a /review and /review";
    let mut skills = PromptSkills::default();
    skills.remember_message(&format!("{ONE}{typed}"));
    skills.loaded(typed, typed.len());
    assert_eq!(skills.live(), [at(2..9, "/review")]);
}

#[test]
fn a_prompt_that_comes_back_in_front_of_a_draft_keeps_both_names() {
    let mut skills = chosen("use /rev", 8, 4, "/review");
    skills.remember("use /review", skills.sent_with("use /review"));
    assert_eq!(skills.names("use /review"), ["/review"]);
    assert!(skills.names("use").is_empty());
    skills.edited("", 0);
    skills.edited("a /pl", 5);
    skills.choose(2..5, "/plan", "/plan ");
    let text = "use /review\na /plan ";
    skills.put_in_front("use /review", text);
    assert_eq!(skills.live(), [at(4..11, "/review"), at(14..19, "/plan")]);
    skills.loaded(text, text.len());
    assert_eq!(skills.live().len(), 2, "the composer holds it now");
}
