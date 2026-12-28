//! The tool filter of one server, read as Hermes reads it.
//!
//! Hermes takes whole lists. An entry is a name or a pattern, and a server that has an `include`
//! list is judged by that list alone, also when it has an `exclude` list too.
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// The filter of a server. No filter at all is an empty list of tools that are off.
#[derive(Clone, Debug, Default)]
pub(super) struct Filter {
    /// The entries name what is on. Otherwise they name what is off.
    pub include: bool,
    pub entries: Vec<String>,
    /// Entries that have no effect now, and that no save can carry over.
    pub lost: Vec<String>,
}

/// What a save sends: whole lists, or neither to remove the filter.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolLists {
    pub include: Option<Vec<String>>,
    pub exclude: Option<Vec<String>>,
}

/// Who decides whether a tool is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Decider {
    /// Its own name in the list, or that the name is not there.
    Name,
    Pattern(String),
    /// The name itself reads as a pattern, or Hermes would shorten it.
    Unwritable,
}

pub(super) fn is_pattern(entry: &str) -> bool {
    entry.contains(['*', '?', '['])
}

fn writable(entry: &str) -> bool {
    !entry.is_empty() && entry.trim() == entry
}

impl Filter {
    pub fn parse(tools: Option<&Value>) -> Self {
        let mut filter = Self::default();
        let Some(tools) = tools.filter(|tools| !tools.is_null()) else {
            return filter;
        };
        let Some(lists) = tools.as_object() else {
            filter.lost.push(shown(tools));
            return filter;
        };
        let include = lists.get("include").unwrap_or(&Value::Null);
        let exclude = lists.get("exclude").unwrap_or(&Value::Null);
        filter.include = include.is_array() || include.is_string();
        let (used, unused) = if filter.include {
            (include, exclude)
        } else {
            (exclude, include)
        };
        for value in listed(used) {
            match value {
                Value::String(entry) if writable(entry) => filter.add(entry.clone()),
                // Hermes compares a number as its text.
                Value::Number(number) => filter.add(number.to_string()),
                other => filter.lost.push(shown(other)),
            }
        }
        filter.lost.extend(listed(unused).map(shown));
        filter
    }

    fn add(&mut self, entry: String) {
        if !self.entries.contains(&entry) {
            self.entries.push(entry);
        }
    }

    pub fn allows(&self, tool: &str) -> bool {
        self.entries.iter().any(|entry| covers(entry, tool)) == self.include
    }

    pub fn decider(&self, tool: &str) -> Decider {
        if let Some(entry) = self
            .entries
            .iter()
            .find(|entry| is_pattern(entry) && covers(entry, tool))
        {
            Decider::Pattern(entry.clone())
        } else if is_pattern(tool) || !writable(tool) {
            Decider::Unwritable
        } else {
            Decider::Name
        }
    }

    /// The entries that stay word for word: patterns, and names that the server does not have.
    pub fn kept<'a>(&'a self, tools: &BTreeSet<&str>) -> Vec<&'a str> {
        self.entries
            .iter()
            .map(String::as_str)
            .filter(|entry| is_pattern(entry) || !tools.contains(entry))
            .collect()
    }

    /// This filter with the changes in it. Only the names of changed tools are added or taken out.
    pub fn with(&self, changes: &BTreeMap<String, bool>, tools: &[&str]) -> Self {
        let mut next = Self {
            include: self.include,
            entries: self.entries.clone(),
            lost: vec![],
        };
        for tool in tools {
            let Some(on) = changes.get(*tool) else {
                continue;
            };
            if *on == self.include {
                next.add((*tool).to_owned());
            } else {
                next.entries.retain(|entry| entry != tool);
            }
        }
        if next.kept(&tools.iter().copied().collect()).is_empty() && !tools.is_empty() {
            if tools.iter().all(|tool| next.allows(tool)) {
                return Self::default();
            }
            if !tools.iter().any(|tool| next.allows(tool)) {
                return Self {
                    include: true,
                    ..Self::default()
                };
            }
        }
        next
    }

    /// The same tools on and off, and nothing else in the lists. The order has no meaning.
    pub fn same(&self, other: &Self) -> bool {
        let set = |entries: &[String]| entries.iter().cloned().collect::<BTreeSet<_>>();
        self.include == other.include
            && set(&self.entries) == set(&other.entries)
            && set(&self.lost) == set(&other.lost)
    }

    pub fn lists(&self) -> ToolLists {
        let entries = Some(self.entries.clone());
        if self.include {
            ToolLists {
                include: entries,
                exclude: None,
            }
        } else {
            ToolLists {
                include: None,
                exclude: entries.filter(|entries| !entries.is_empty()),
            }
        }
    }
}

fn listed(value: &Value) -> impl Iterator<Item = &Value> {
    match value {
        Value::Null => &[],
        Value::Array(items) => items.as_slice(),
        single => std::slice::from_ref(single),
    }
    .iter()
}

fn shown(value: &Value) -> String {
    match value {
        Value::String(text) if writable(text) => text.clone(),
        other => other.to_string(),
    }
}

fn covers(entry: &str, tool: &str) -> bool {
    entry == tool || (is_pattern(entry) && matches(entry, tool))
}

/// `fnmatch.fnmatchcase` of Python: `*`, `?`, `[abc]`, `[a-c]` and `[!abc]`, upper and lower case
/// apart. A bracket that is never closed stands for itself.
fn matches(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let (mut p, mut t) = (0, 0);
    // Where to go on when the rest does not fit: after the last star, one character later.
    let mut star = None;
    loop {
        if pattern.get(p) == Some(&'*') {
            p += 1;
            star = Some((p, t));
            continue;
        }
        if t == text.len() && p == pattern.len() {
            return true;
        }
        let step = text
            .get(t)
            .and_then(|c| one(pattern.get(p..).unwrap_or_default(), *c));
        if let Some(length) = step {
            p += length;
            t += 1;
        } else if let Some((after, from)) = star.filter(|(_, from)| *from < text.len()) {
            p = after;
            t = from + 1;
            star = Some((after, t));
        } else {
            return false;
        }
    }
}

/// How much of the pattern `c` uses up, when it fits.
fn one(pattern: &[char], c: char) -> Option<usize> {
    let first = *pattern.first()?;
    if first == '?' {
        return Some(1);
    }
    if first == '[' {
        let negated = pattern.get(1) == Some(&'!');
        let start = 1 + usize::from(negated);
        // A closing bracket in the first place stands for itself.
        let close = pattern
            .iter()
            .skip(start + 1)
            .position(|c| *c == ']')
            .map(|found| start + 1 + found);
        if let Some(close) = close {
            return (in_class(&pattern[start..close], c) != negated).then_some(close + 1);
        }
    }
    (first == c).then_some(1)
}

fn in_class(class: &[char], c: char) -> bool {
    let mut rest = class;
    loop {
        rest = match rest {
            [] => return false,
            [low, '-', high, tail @ ..] => {
                if (*low..=*high).contains(&c) {
                    return true;
                }
                tail
            }
            [single, tail @ ..] => {
                if *single == c {
                    return true;
                }
                tail
            }
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn filter(tools: Value) -> Filter {
        Filter::parse(Some(&tools))
    }

    fn change(tools: Value, changes: &[(&str, bool)]) -> ToolLists {
        let changes = changes
            .iter()
            .map(|(name, on)| ((*name).to_owned(), *on))
            .collect();
        filter(tools)
            .with(&changes, &["add_book", "delete_book", "find_book"])
            .lists()
    }

    fn include(names: &[&str]) -> ToolLists {
        ToolLists {
            include: Some(names.iter().map(|name| (*name).to_owned()).collect()),
            exclude: None,
        }
    }

    fn exclude(names: &[&str]) -> ToolLists {
        ToolLists {
            include: None,
            exclude: Some(names.iter().map(|name| (*name).to_owned()).collect()),
        }
    }

    /// Each row was compared with `fnmatch.fnmatchcase` of Python 3.14.
    #[test]
    fn patterns_match_as_in_python() {
        for (pattern, text, expected) in [
            ("*", "", true),
            ("delete_*", "delete_book", true),
            ("delete_*", "undelete_book", false),
            ("*_book", "add_book", true),
            ("*book*shelf", "book_a_book_shelf", true),
            ("a*b*c", "a_c_b", false),
            ("?dd_book", "add_book", true),
            ("?dd_book", "dd_book", false),
            ("Add_*", "add_book", false),
            ("tool_[0-3]", "tool_2", true),
            ("tool_[0-3]", "tool_4", false),
            ("tool_[!0-3]", "tool_4", true),
            ("tool_[!0-3]", "tool_2", false),
            ("tool_[]x]", "tool_]", true),
            ("tool_[!]x]", "tool_]", false),
            ("tool_[a-]", "tool_-", true),
            ("tool_[3-1]", "tool_2", false),
            ("tool_[!3-1]", "tool_2", true),
            ("tool_[a-c-e]", "tool_-", true),
            ("tool_[a-c-e]", "tool_d", false),
            ("tool_[1", "tool_[1", true),
            ("tool_[1", "tool_1", false),
            ("[*]", "*", true),
            ("[*]", "a", false),
        ] {
            assert_eq!(matches(pattern, text), expected, "{pattern} {text}");
        }
        assert!(!matches(&"*a".repeat(40), &"a".repeat(39)));
        assert!(!matches(
            &format!("{}b", "*a".repeat(40)),
            &"a".repeat(2000)
        ));
    }

    #[test]
    fn an_include_list_alone_decides_when_there_are_both() {
        let both = filter(json!({"include":["add_book","find_*"],"exclude":["add_book","find_*"]}));
        assert!(both.allows("add_book") && both.allows("find_book"));
        assert!(!both.allows("delete_book"));
        assert_eq!(both.lost, ["add_book", "find_*"]);
        assert!(filter(json!({"include":null,"exclude":["add_book"]})).allows("find_book"));
        assert!(!filter(json!({"include":[]})).allows("find_book"));
        assert!(filter(json!({"exclude":[]})).allows("find_book"));
        assert!(filter(json!({"prompts":false})).same(&Filter::default()));
    }

    #[test]
    fn a_text_is_a_list_of_one_and_what_cannot_be_sent_is_named() {
        assert!(
            filter(json!({"include":"add_book"})).same(&filter(json!({"include":["add_book"]})))
        );
        assert!(!filter(json!({"exclude":"delete_*"})).allows("delete_book"));
        let odd = filter(json!({"exclude":["add_book"," find_book","",true,7]}));
        assert_eq!(odd.entries, ["add_book", "7"]);
        assert_eq!(odd.lost, ["\" find_book\"", "\"\"", "true"]);
        assert_eq!(filter(json!("not a map")).lost, ["not a map"]);
        assert_eq!(filter(json!({"include":3,"exclude":["x"]})).lost, ["3"]);
    }

    #[test]
    fn a_change_touches_only_the_names_that_changed() {
        for (before, changes, after) in [
            (
                Value::Null,
                &[("find_book", false)][..],
                exclude(&["find_book"]),
            ),
            (
                json!({"exclude":["find_book"]}),
                &[("find_book", true)],
                ToolLists::default(),
            ),
            (
                json!({"exclude":["old_tool","delete_*","find_book"]}),
                &[("find_book", true), ("add_book", false)],
                exclude(&["old_tool", "delete_*", "add_book"]),
            ),
            (
                json!({"include":["old_tool","find_book"]}),
                &[("find_book", false), ("add_book", true)],
                include(&["old_tool", "add_book"]),
            ),
            (
                json!({"include":["add_book","delete_book"]}),
                &[("find_book", true)],
                ToolLists::default(),
            ),
            (
                json!({"include":["add_book","delete_book","find_*"]}),
                &[("add_book", false)],
                include(&["delete_book", "find_*"]),
            ),
            (
                json!({"include":["find_*","add_book"]}),
                &[("delete_book", true)],
                include(&["find_*", "add_book", "delete_book"]),
            ),
        ] {
            assert_eq!(change(before.clone(), changes), after, "{before}");
        }
    }

    #[test]
    fn all_off_is_an_empty_include_list_only_when_nothing_has_to_stay() {
        let off = &[
            ("add_book", false),
            ("delete_book", false),
            ("find_book", false),
        ][..];
        assert_eq!(change(Value::Null, off), include(&[]));
        assert_eq!(change(json!({"include":["add_book"]}), off), include(&[]));
        assert_eq!(
            change(json!({"include":["add_book","old_tool"]}), off),
            include(&["old_tool"])
        );
        assert_eq!(
            change(json!({"exclude":["old_*"]}), off),
            exclude(&["old_*", "add_book", "delete_book", "find_book"])
        );
    }

    #[test]
    fn a_pattern_or_an_odd_name_is_not_switched_alone() {
        let some = filter(json!({"exclude":["delete_*","add_book"]}));
        assert_eq!(
            some.decider("delete_book"),
            Decider::Pattern("delete_*".into())
        );
        assert_eq!(some.decider("add_book"), Decider::Name);
        assert_eq!(some.decider("find_book"), Decider::Name);
        assert_eq!(some.decider("find_[x]"), Decider::Unwritable);
        assert_eq!(some.decider(" find"), Decider::Unwritable);
        assert_eq!(
            some.kept(&BTreeSet::from(["delete_book"])),
            ["delete_*", "add_book"]
        );
    }
}
