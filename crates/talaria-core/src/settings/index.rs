//! The settings of `/config` as the slash list searches them.
//!
//! The gateway's schema is read once and turned into this index, so a key pressed in the list
//! only compares lower-case text that is already there.

use super::ConfigSchemaView;

/// The shortest search that settings answer. A search this short finds only a whole part of a
/// key, such as `ui`; a longer one also finds text inside keys and descriptions.
pub const SEARCH_CHARS: usize = 2;

/// One setting as the list shows it.
#[derive(Clone, PartialEq, Eq)]
pub struct IndexedSetting {
    /// The key, as `/config` names the row.
    pub key: String,
    /// What the gateway says about it. Empty when it only repeats the key.
    pub description: String,
    key_lower: String,
    description_lower: String,
}

/// Every setting that `/config` shows, in its order.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct SettingsIndex {
    settings: Vec<IndexedSetting>,
}

impl SettingsIndex {
    /// Index the schema that `/config` draws its rows from.
    #[must_use]
    pub fn new(mut schema: ConfigSchemaView) -> Self {
        schema.complete_help();
        let settings = schema
            .ordered_fields()
            .into_iter()
            .map(|field| {
                let description = field.description.trim();
                let description = if description == field.key {
                    String::new()
                } else {
                    description.to_owned()
                };
                IndexedSetting {
                    key: field.key.clone(),
                    key_lower: field.key.to_lowercase(),
                    description_lower: description.to_lowercase(),
                    description,
                }
            })
            .collect();
        Self { settings }
    }

    /// How many settings there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.settings.len()
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.settings.is_empty()
    }

    /// The settings that `query` finds: first where a part of the key is the word, then where a
    /// part starts with it, then where the key holds it, then where a word of the description
    /// starts with it, then where the description holds it. Equal ones keep the order of
    /// `/config`.
    #[must_use]
    pub fn search(&self, query: &str) -> Vec<&IndexedSetting> {
        let query = query.to_lowercase();
        let chars = query.chars().count();
        if chars < SEARCH_CHARS {
            return Vec::new();
        }
        let mut found: Vec<(u8, &IndexedSetting)> = self
            .settings
            .iter()
            .filter_map(|setting| setting.place(&query).map(|place| (place, setting)))
            .filter(|(place, _)| *place == 0 || chars > SEARCH_CHARS)
            .collect();
        found.sort_by_key(|(place, _)| *place);
        found.into_iter().map(|(_, setting)| setting).collect()
    }
}

impl IndexedSetting {
    fn place(&self, query: &str) -> Option<u8> {
        let words = |text: &str, wanted: fn(&str, &str) -> bool| {
            text.split(|ch: char| !ch.is_alphanumeric())
                .any(|word| wanted(word, query))
        };
        let starts = |word: &str, query: &str| word.starts_with(query);
        if self.key_lower.contains(query) {
            Some(
                if self.key_lower == query || words(&self.key_lower, |word, query| word == query) {
                    0
                } else if words(&self.key_lower, starts) {
                    1
                } else {
                    2
                },
            )
        } else if self.description_lower.contains(query) {
            Some(if words(&self.description_lower, starts) {
                3
            } else {
                4
            })
        } else {
            None
        }
    }
}

impl std::fmt::Debug for SettingsIndex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettingsIndex")
            .field("settings", &self.settings.len())
            .finish()
    }
}
