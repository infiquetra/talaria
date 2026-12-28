//! What a plugin may do, as its manifest declares it.

use super::text::{clean, scalar, values};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// The kinds that Hermes compares before it asks, with the words it uses for them.
const KINDS: [(&str, &str); 9] = [
    ("capabilities", "host capabilities"),
    ("tools", "tools"),
    ("hooks", "hooks"),
    ("middleware", "middleware"),
    ("model_providers", "model provider packages"),
    ("python_dependencies", "Python dependencies"),
    ("desktop", "Desktop UI half"),
    ("requires_auth", "your sign-in for"),
    ("oauth", "your OAuth sign-in for"),
];
/// Where a manifest declares a kind. The first key that holds a list counts.
const KEYS: [(&str, &[&str]); 7] = [
    ("capabilities", &["capabilities"]),
    ("tools", &["provides_tools"]),
    ("hooks", &["provides_hooks", "hooks"]),
    ("middleware", &["provides_middleware"]),
    ("model_providers", &["provides_model_providers"]),
    ("python_dependencies", &["python_dependencies"]),
    ("requires_auth", &["requires_auth"]),
];

/// The rights of a plugin by kind, such as `tools` with the names of its tools.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rights(BTreeMap<String, BTreeSet<String>>);

impl Rights {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn add(&mut self, kind: &str, names: impl IntoIterator<Item = String>) {
        let mut names = names.into_iter().peekable();
        if names.peek().is_some() {
            self.0.entry(kind.to_owned()).or_default().extend(names);
        }
    }

    /// The `delta` that Hermes sends with its question.
    pub fn from_delta(delta: &Value) -> Self {
        let mut rights = Self::default();
        for (kind, names) in delta.as_object().into_iter().flatten() {
            rights.add(
                kind,
                names
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(clean),
            );
        }
        rights
    }

    /// Read a manifest, `plugin.yaml` or `plugin.json`.
    ///
    /// `None` when a declaration is written in a way this reader does not know. A guess would let a
    /// new right pass without a word.
    pub fn from_manifest(text: &str, has_desktop_half: bool) -> Option<Self> {
        let mut rights = if text.trim_start().starts_with('{') {
            Self::from_json(&serde_json::from_str(text).ok()?)?
        } else {
            Self::from_yaml(text)?
        };
        if has_desktop_half {
            rights.add("desktop", ["yes".to_owned()]);
        }
        Some(rights)
    }

    fn from_json(manifest: &Value) -> Option<Self> {
        let manifest = manifest.as_object()?;
        let mut rights = Self::default();
        for (kind, keys) in KEYS {
            if let Some(list) = keys
                .iter()
                .find_map(|key| manifest.get(*key).and_then(Value::as_array))
            {
                rights.add(
                    kind,
                    list.iter().filter_map(|value| match value {
                        Value::String(text) => Some(clean(text)),
                        Value::Number(number) => Some(number.to_string()),
                        _ => None,
                    }),
                );
            }
        }
        if let Some(oauth) = manifest.get("oauth").filter(|value| !value.is_null()) {
            rights.add("oauth", [oauth.to_string()]);
        }
        Some(rights)
    }

    /// Only the top level counts, so this reads the named lists and passes over the rest.
    fn from_yaml(text: &str) -> Option<Self> {
        let mut blocks: BTreeMap<&str, (&str, Vec<&str>)> = BTreeMap::new();
        let mut current: Option<&str> = None;
        for line in text.lines() {
            let line = line.trim_end();
            if line.is_empty() || line.trim_start().starts_with('#') || line == "---" {
                continue;
            }
            if line == "..." {
                break;
            }
            if line.starts_with([' ', '\t']) || line == "-" || line.starts_with("- ") {
                if let Some(key) = current {
                    blocks.get_mut(key)?.1.push(line);
                }
                continue;
            }
            let (key, raw) = line.split_once(':')?;
            let key = key.trim_end().trim_matches(['"', '\'']);
            // Merged and nested documents can declare more than this reader sees.
            if key == "<<" || key.starts_with(['?', '&', '*', '!']) {
                return None;
            }
            if blocks.insert(key, (raw.trim(), Vec::new())).is_some() {
                return None;
            }
            current = Some(key);
        }
        let mut rights = Self::default();
        for (kind, keys) in KEYS {
            for key in keys {
                let Some((raw, children)) = blocks.get(key) else {
                    continue;
                };
                if let Some(names) = yaml_list(raw, children)? {
                    rights.add(kind, names);
                    break;
                }
            }
        }
        if let Some((raw, children)) = blocks.get("oauth")
            && !(children.is_empty() && matches!(*raw, "" | "[]" | "{}" | "~" | "null"))
        {
            let text = std::iter::once(*raw)
                .chain(children.iter().map(|line| line.trim()))
                .collect::<Vec<_>>()
                .join(" ");
            rights.add("oauth", [text]);
        }
        Some(rights)
    }

    /// What `self` has and neither `before` nor `shown` had.
    ///
    /// `same_version` says that this is the version the question was about. Hermes describes a
    /// sign-in in its own words, so only then does its question answer for that kind too.
    pub fn beyond(&self, before: &Self, shown: &Self, same_version: bool) -> Self {
        let mut extra = Self::default();
        for (kind, names) in &self.0 {
            let seen = |name: &String| {
                [before, shown]
                    .iter()
                    .any(|rights| rights.0.get(kind).is_some_and(|names| names.contains(name)))
            };
            let described = shown.0.contains_key(kind)
                && (kind == "desktop" || (kind == "oauth" && same_version));
            if !described {
                extra.add(kind, names.iter().filter(|name| !seen(name)).cloned());
            }
        }
        extra
    }

    /// One line for each kind, in the words of Hermes.
    pub fn lines(&self) -> Vec<String> {
        let label = |kind: &str| {
            KINDS
                .iter()
                .find(|(name, _)| *name == kind)
                .map_or_else(|| clean(kind), |(_, label)| (*label).to_owned())
        };
        self.0
            .iter()
            .map(|(kind, names)| {
                if matches!(kind.as_str(), "desktop" | "oauth") {
                    return label(kind).trim_end_matches(" for").to_owned();
                }
                let names: Vec<_> = names.iter().map(|name| clean(name)).collect();
                format!("{}: {}", label(kind), names.join(", "))
            })
            .collect()
    }
}

/// `Some(None)` when the value is not a list, which Hermes passes over.
fn yaml_list(raw: &str, children: &[&str]) -> Option<Option<Vec<String>>> {
    let raw = if raw.starts_with('#') { "" } else { raw };
    if raw.starts_with('[') {
        return if children.is_empty() {
            values(raw).map(Some)
        } else {
            None
        };
    }
    if !raw.is_empty() {
        return if raw.starts_with(['*', '&', '!']) {
            None
        } else {
            Some(None)
        };
    }
    let Some(first) = children.first() else {
        return Some(None);
    };
    let indent = |line: &str| line.len() - line.trim_start().len();
    let level = indent(first);
    if !first.trim_start().starts_with("- ") {
        return Some(None);
    }
    children
        .iter()
        .map(|line| {
            if indent(line) != level {
                return None;
            }
            scalar(line.trim_start().strip_prefix("- ")?)
        })
        .collect::<Option<Vec<_>>>()
        .map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn manifest(text: &str) -> Rights {
        Rights::from_manifest(text, false).unwrap()
    }

    #[test]
    fn a_manifest_names_its_rights_in_every_usual_form() {
        let yaml = "---\nname: notes # a comment\nversion: 1.1.0\nprovides_tools:\n  - notes_read\n  - \"notes_write\"\nhooks: [on_start, 'on_end']\npython_dependencies:\n- httpx>=0.27\nconfig:\n  tools:\n    - not_a_right\ncapabilities: []\n";
        let json = json!({
            "provides_tools": ["notes_write", "notes_read"],
            "provides_hooks": ["on_end", "on_start"],
            "python_dependencies": ["httpx>=0.27"]
        })
        .to_string();
        let expected = [
            "hooks: on_end, on_start",
            "Python dependencies: httpx>=0.27",
            "tools: notes_read, notes_write",
        ];
        assert_eq!(manifest(yaml).lines(), expected);
        assert_eq!(manifest(&json).lines(), expected);
        assert_eq!(
            Rights::from_manifest("name: a\n", true).unwrap().lines(),
            ["Desktop UI half"]
        );
    }

    #[test]
    fn a_declaration_that_cannot_be_read_is_not_taken_for_none() {
        for text in [
            "provides_tools: *shared\n",
            "provides_tools: [a,\n  b]\n",
            "provides_tools:\n  - name: a\n",
            "provides_tools: [a]\nprovides_tools: [b]\n",
            "<<: *base\nname: a\n",
            "no mapping\n",
            "{\"provides_tools\": [",
        ] {
            assert_eq!(Rights::from_manifest(text, false), None, "{text}");
        }
        // Hermes itself passes over a value that is not a list.
        assert!(manifest("provides_tools: notes\n").is_empty());
    }

    #[test]
    fn only_what_was_neither_there_nor_shown_is_extra() {
        let before = manifest("provides_tools: [read]\n");
        let shown = Rights::from_delta(&json!({"tools": ["write"], "desktop": ["plugin.js"]}));
        let same = Rights::from_manifest("provides_tools: [read, write]\n", true).unwrap();
        assert!(same.beyond(&before, &shown, true).is_empty());
        let more = manifest("provides_tools: [read, write, shell]\nhooks: [on_start]\n");
        assert_eq!(
            more.beyond(&before, &shown, false).lines(),
            ["hooks: on_start", "tools: shell"]
        );
        let sign_in = manifest("oauth:\n  - id: a\n");
        let asked = Rights::from_delta(&json!({"oauth": ["a (host -> host; scope; store=file)"]}));
        assert!(sign_in.beyond(&before, &asked, true).is_empty());
        assert_eq!(
            sign_in.beyond(&before, &asked, false).lines(),
            ["your OAuth sign-in"]
        );
    }
}
