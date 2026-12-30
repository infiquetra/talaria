use std::sync::Mutex;

use serde_json::json;

use super::*;

type Answer = Box<dyn Fn(&str, &str, &Value) -> Result<Value, CallFailure> + Send + Sync>;

struct Scripted {
    scope: SideScope,
    answer: Answer,
    asked: Mutex<Vec<(String, String, Value)>>,
}

impl Scripted {
    fn new(
        profiles: &[&str],
        answer: impl Fn(&str, &str, &Value) -> Result<Value, CallFailure> + Send + Sync + 'static,
    ) -> Self {
        Self {
            scope: SideScope::Host {
                profiles: profiles.iter().map(|name| (*name).to_owned()).collect(),
            },
            answer: Box::new(answer),
            asked: Mutex::default(),
        }
    }

    fn methods(&self) -> Vec<String> {
        let asked = self.asked.lock().unwrap();
        asked
            .iter()
            .map(|(profile, method, _)| format!("{profile} {method}"))
            .collect()
    }
}

impl Hermes for Scripted {
    async fn scope(&self) -> Result<SideScope, String> {
        Ok(self.scope.clone())
    }

    fn own(&self) -> &str {
        "one"
    }

    async fn ask(
        &self,
        profile: &str,
        method: &'static str,
        params: Value,
    ) -> Result<Value, CallFailure> {
        let call = (profile.to_owned(), method.to_owned(), params.clone());
        self.asked.lock().unwrap().push(call);
        (self.answer)(profile, method, &params)
    }
}

fn refused(code: i64, reason: &str) -> CallFailure {
    CallFailure::Refused {
        code,
        message: reason.to_owned(),
        reason: Some(reason.to_owned()),
        data: Value::Null,
    }
}

fn room(id: &str) -> Value {
    json!({"room_id": id, "name": id, "authority_epoch": 1, "authority_gateway_id": "g",
        "created_at": 1.0, "revision": 1, "updated_at": 2.0, "members": []})
}

fn ids(list: &RoomList) -> Vec<(String, String)> {
    let keys = list.rooms.iter().map(|room| &room.key);
    keys.map(|key| (key.profile.clone(), key.room_id.clone()))
        .collect()
}

fn pair(profile: &str, id: &str) -> (String, String) {
    (profile.to_owned(), id.to_owned())
}

#[tokio::test]
async fn one_question_brings_the_rooms_of_all_profiles_page_by_page() {
    let hermes = Scripted::new(&["one", "two"], |_, method, params| {
        assert_eq!(method, "groups.list_all");
        let mut listed = room("a");
        listed["profile"] = json!("two");
        let is_first = params["offset"] == 0;
        listed["room_id"] = json!(if is_first { "a" } else { "b" });
        let next = is_first.then_some(1);
        Ok(json!({"rooms": [listed], "next_offset": next, "unread_profiles": ["three"]}))
    });
    let list = list(&hermes).await.unwrap();
    assert_eq!(ids(&list), [pair("two", "a"), pair("two", "b")]);
    assert_eq!(list.unread, ["three"]);
    assert_eq!(hermes.methods().len(), 2);
}

#[tokio::test]
async fn an_older_hermes_is_asked_for_each_profile() {
    let hermes = Scripted::new(&["one", "two", "three"], |profile, method, _| {
        match (method, profile) {
            ("groups.list_all", _) => Err(refused(NO_METHOD, "unknown_method")),
            (_, "two") => Err(refused(5001, "storage_unavailable")),
            _ => Ok(json!({"rooms": [room("a")], "next_offset": null})),
        }
    });
    let list = list(&hermes).await.unwrap();
    assert_eq!(ids(&list), [pair("one", "a"), pair("three", "a")]);
    assert_eq!(list.unread, ["two"]);
}

#[tokio::test]
async fn a_hermes_without_group_chats_is_told_from_one_that_fails() {
    let hermes = Scripted::new(&["one", "two"], |_, _, _| {
        Err(refused(NO_METHOD, "unknown_method"))
    });
    assert_eq!(list(&hermes).await, Err(Failure::NoMethod));
    let hermes = Scripted::new(&["one"], |_, _, _| Err(CallFailure::Dropped));
    assert_eq!(list(&hermes).await, Err(Failure::Lost));
    assert_eq!(hermes.methods(), ["one groups.list_all"]);
}

#[tokio::test]
async fn a_connection_for_one_profile_lists_the_rooms_of_that_one() {
    let mut hermes = Scripted::new(&[], |_, _, _| Ok(json!({"rooms": [room("a")]})));
    hermes.scope = SideScope::ProfileOnly {
        profile: "one".to_owned(),
        why: "refused".to_owned(),
    };
    let list = list(&hermes).await.unwrap();
    assert_eq!(list.only.as_deref(), Some("one"));
    assert_eq!(hermes.methods(), ["one groups.list"]);
}

#[tokio::test]
async fn a_room_is_only_read_and_with_the_profile_that_has_it() {
    let hermes = Scripted::new(&["one"], |_, method, params| {
        assert_eq!(params["room_id"], "a");
        match method {
            "groups.state" => Ok(json!({"room": room("a")})),
            "groups.log" => {
                assert_eq!(
                    (&params["since_seq"], &params["limit"]),
                    (&json!(7), &json!(3))
                );
                Ok(
                    json!({"events": [], "cursor": 7, "latest_seq": 7, "has_more": false,
                    "authority": {"epoch": 1, "gateway_id": "g"}}),
                )
            }
            other => panic!("{other}"),
        }
    });
    let key = RoomKey {
        profile: "two".to_owned(),
        room_id: "a".to_owned(),
    };
    state(&hermes, &key, false).await.unwrap();
    log(&hermes, &key, 7, 3).await.unwrap();
    assert_eq!(hermes.methods(), ["two groups.state", "two groups.log"]);
}
