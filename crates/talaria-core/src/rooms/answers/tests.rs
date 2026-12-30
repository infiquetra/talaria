use super::*;

fn member(name: &str) -> Member {
    Member {
        id: format!("m-{name}"),
        name: name.to_owned(),
        handle: name.to_owned(),
        alias: Some(name.to_owned()),
    }
}

fn room() -> Vec<Member> {
    vec![member("ada"), member("bob"), member("cleo")]
}

fn names(text: &str) -> Vec<String> {
    match Answers::of(text, &room(), &Rule::Everyone) {
        Answers::These { names, .. } => names,
        other => panic!("{text}: {other:?}"),
    }
}

/// What the resolver of Hermes answered for the same texts and the same three members.
#[test]
fn it_reads_names_as_hermes_does() {
    let all = ["ada", "bob", "cleo"];
    for text in [
        "hello",
        "@ada. what do you think",
        "@ada: what",
        "@zoe",
        "@all",
        "@Everyone",
        "@ada and @all",
        "@-ada",
        "@ ada",
        "@adam",
        "@ada-",
        "@@",
    ] {
        assert_eq!(names(text), all, "{text}");
    }
    for text in [
        "@ada, what",
        "@ADA",
        "bob@ada",
        "(@ada)",
        "@@ada",
        "@ada\nnext",
        "@zoe @ada",
        "@ada!",
        "@ada/x",
    ] {
        assert_eq!(names(text), ["ada"], "{text}");
    }
    assert_eq!(
        names("@cleo @ada"),
        ["ada", "cleo"],
        "in the order of the room"
    );
}

#[test]
fn a_profile_is_known_by_its_own_name_unless_somebody_else_has_it() {
    let mut members = room();
    members[0].handle = "boss".to_owned();
    let of = |text: &str, members: &[Member]| Answers::of(text, members, &Rule::Everyone);
    let only = |name: &str| Answers::These {
        names: vec![name.to_owned()],
        stranger: None,
    };
    assert_eq!(of("@boss", &members), only("ada"));
    assert_eq!(of("@ada", &members), only("ada"));
    // The handle of one wins over the profile of another.
    members[1].handle = "ada".to_owned();
    assert_eq!(of("@ada", &members), only("bob"));
    // A member on another computer has only its handle.
    let mut members = room();
    members[0].handle = "boss".to_owned();
    members[0].alias = None;
    let answers = of("@ada", &members);
    assert!(
        matches!(&answers, Answers::These { names, stranger }
        if names.len() == 3 && stranger.as_deref() == Some("ada")),
        "{answers:?}"
    );
    let texts = answers.texts();
    assert_eq!(texts[1], "Nobody here is called @ada: 3 members answer.");
}

#[test]
fn it_says_what_it_can_not_know() {
    let mut members = room();
    members[2] = member("default");
    let of = |text: &str, rule: &Rule| Answers::of(text, &members, rule);
    // Whether another profile has this name is not told.
    assert_eq!(of("@hermes", &Rule::Everyone), Answers::Unknown { most: 3 });
    assert_eq!(of("hello", &Rule::Unknown), Answers::Unknown { most: 3 });
    assert!(matches!(of("@bob", &Rule::Unknown), Answers::These { names, .. } if names == ["bob"]));
    assert_eq!(of("hello", &Rule::Auto), Answers::Room { most: 3 });
    assert!(matches!(of("@all", &Rule::Auto), Answers::These { names, .. } if names.len() == 3));
    let lead = Rule::Lead("m-bob".to_owned());
    let answers = of("hello", &lead);
    assert_eq!(
        answers.texts()[1],
        "bob decides who answers: at most 3 members."
    );
    assert!(matches!(of("@ada", &lead), Answers::These { names, .. } if names == ["ada"]));
    // One that left leads nobody.
    let gone = Rule::Lead("m-old".to_owned());
    assert!(matches!(of("hello", &gone), Answers::These { names, .. } if names.len() == 3));
}

#[test]
fn it_counts_in_words() {
    let texts = Answers::of("hi", &room(), &Rule::Everyone).texts();
    assert_eq!(texts[1], "3 members answer: ada, bob and cleo.");
    assert_eq!(texts[2], "3 members answer.");
    let texts = Answers::of("@bob hi", &room(), &Rule::Everyone).texts();
    assert_eq!(texts[1], "1 member answers: bob.");
}
