//! The field for a key of a toolset. What is typed stays here and never enters application state.

use talaria_core::capabilities::{CapEffect, CapInput, CapView, KeyAction};
use talaria_core::providers::ProvidersKey;
use talaria_tui::keys::{Key, KeyCode, KeyKind};
use talaria_tui::providers::{SecretField, SecretOutcome, mask};
use zeroize::Zeroizing;

#[derive(Default)]
pub struct CapabilitiesWiring {
    field: SecretField,
}

impl CapabilitiesWiring {
    /// What a key does while the field is open. The caller sends no other key on.
    pub fn route_key(&mut self, key: &Key) -> Option<CapInput> {
        if key.kind == KeyKind::Release || key.mods.alt || key.mods.super_key || key.mods.other {
            return None;
        }
        let edit = match key.code {
            KeyCode::Char('u') if key.mods.ctrl => ProvidersKey::CtrlU,
            _ if key.mods.ctrl => return None,
            KeyCode::Char(ch) => ProvidersKey::Char(ch),
            KeyCode::Backspace => ProvidersKey::Backspace,
            KeyCode::Enter => {
                return Some(CapInput::SecretSubmitted {
                    empty: self.field.value().trim().is_empty(),
                });
            }
            KeyCode::Esc => return Some(CapInput::Key(KeyAction::Cancel)),
            _ => return None,
        };
        edited(self.field.handle_key(&edit))
    }

    pub fn route_paste(&mut self, text: &str) -> Option<CapInput> {
        edited(self.field.handle_paste(text))
    }

    /// Hand the value to the request that carries it, and keep none of it.
    pub fn take(&mut self, effect: &CapEffect) -> Option<Zeroizing<String>> {
        if !matches!(effect, CapEffect::SaveKey { .. }) {
            return None;
        }
        let typed = self.field.value().trim();
        let mut value = Zeroizing::new(String::with_capacity(typed.len()));
        value.push_str(typed);
        self.field.clear();
        (!value.is_empty()).then_some(value)
    }

    pub fn forget(&mut self) {
        self.field.clear();
    }

    #[must_use]
    pub fn secret_len(&self) -> usize {
        self.field.len()
    }

    /// What the field shows: dots for a key, and an address as it was typed.
    #[must_use]
    pub fn shown(&self, view: &CapView) -> Zeroizing<String> {
        Zeroizing::new(match &view.secret {
            Some(prompt) if prompt.open => self.field.value().to_string(),
            Some(_) => mask(self.field.len()),
            None => String::new(),
        })
    }
}

fn edited(outcome: SecretOutcome) -> Option<CapInput> {
    matches!(outcome, SecretOutcome::Edited { .. } | SecretOutcome::Clear)
        .then_some(CapInput::SecretEdited)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{buffer::Buffer, layout::Rect};
    use serde_json::json;
    use talaria_core::capabilities::{CapData, CapTab, CapabilitiesState, ToolsetSetup};
    use talaria_tui::theme::surfaces::ViewStyles;

    const SECRET: &str = "tvly-invented-0123456789";

    fn key(code: KeyCode) -> Key {
        Key {
            code,
            mods: Default::default(),
            kind: KeyKind::Press,
        }
    }
    fn press(state: &mut CapabilitiesState, action: KeyAction) -> Vec<CapEffect> {
        state.update(CapInput::Key(action), 0)
    }
    /// The page of the provider with the given key, with the field for it open.
    fn at_the_field(name: &str) -> CapabilitiesState {
        let mut state = CapabilitiesState::new("fixture".into(), None, CapTab::Toolsets);
        state.update(CapInput::Open(CapTab::Toolsets), 0);
        let rows = CapData::from_json(
            CapTab::Toolsets,
            &json!([{"name":"web","label":"Web","enabled":true,"configured":false}]),
        )
        .unwrap();
        state.update(
            CapInput::Loaded {
                tab: CapTab::Toolsets,
                generation: 1,
                result: Ok(rows),
            },
            0,
        );
        press(&mut state, KeyAction::Enter);
        let setup = ToolsetSetup::from_json(&json!({"has_category":true,"providers":[
            {"name":"One","status":"needs_keys","env_vars":[{"key":name,"is_set":false}]}
        ]}))
        .unwrap();
        state.update(
            CapInput::SetupLoaded {
                generation: 1,
                result: Ok(setup),
            },
            0,
        );
        press(&mut state, KeyAction::Enter);
        press(&mut state, KeyAction::Down);
        press(&mut state, KeyAction::Enter);
        assert!(state.view().secret.is_some());
        state
    }
    fn drawn(state: &CapabilitiesState, wiring: &CapabilitiesWiring, width: u16) -> String {
        let view = state.view();
        let area = Rect::new(0, 0, width, 24);
        let mut buffer = Buffer::empty(area);
        talaria_tui::capabilities::draw_capabilities_with_secret(
            &view,
            &wiring.shown(&view),
            area,
            &mut buffer,
            &ViewStyles::default(),
        );
        buffer.content.iter().map(|cell| cell.symbol()).collect()
    }
    fn typed(wiring: &mut CapabilitiesWiring, state: &mut CapabilitiesState, text: &str) {
        for ch in text.chars() {
            let input = wiring.route_key(&key(KeyCode::Char(ch))).expect("an edit");
            assert_eq!(input, CapInput::SecretEdited);
            assert!(state.update(input, 0).is_empty());
        }
    }

    #[test]
    fn no_character_of_a_key_is_drawn_or_enters_the_state() {
        for width in [60, 120] {
            let mut state = at_the_field("EXAMPLE_API_KEY");
            let mut wiring = CapabilitiesWiring::default();
            for (i, ch) in SECRET.chars().enumerate() {
                typed(&mut wiring, &mut state, &ch.to_string());
                let screen = drawn(&state, &wiring, width);
                assert!(!screen.contains(&SECRET[..=i.max(3)]), "{screen}");
                assert!(screen.contains(&"•".repeat(i + 1)));
            }
            assert!(!format!("{state:?} {:?}", state.view()).contains("tvly"));
            let input = wiring.route_key(&key(KeyCode::Enter)).unwrap();
            let effects = state.update(input, 0);
            assert!(!format!("{effects:?}").contains("tvly"));
            let value = effects.iter().find_map(|effect| wiring.take(effect));
            assert_eq!(value.unwrap().as_str(), SECRET);
            assert_eq!(wiring.secret_len(), 0);
            assert!(!drawn(&state, &wiring, width).contains("tvly"));
        }
    }

    #[test]
    fn an_address_is_seen_while_it_is_typed() {
        let mut state = at_the_field("EXAMPLE_API_URL");
        let mut wiring = CapabilitiesWiring::default();
        typed(&mut wiring, &mut state, "http://search.example");
        assert!(drawn(&state, &wiring, 60).contains("EXAMPLE_API_URL: http://search.example"));
        assert!(!format!("{state:?} {:?}", state.view()).contains("search.example"));
    }

    #[test]
    fn blank_text_is_never_sent_and_every_way_out_erases_the_field() {
        let mut state = at_the_field("EXAMPLE_API_KEY");
        let mut wiring = CapabilitiesWiring::default();
        for text in ["", "   "] {
            typed(&mut wiring, &mut state, text);
            let input = wiring.route_key(&key(KeyCode::Enter)).unwrap();
            assert_eq!(input, CapInput::SecretSubmitted { empty: true });
            assert!(state.update(input, 0).is_empty());
        }
        assert!(state.view().message.join(" ").contains("nothing was sent"));
        wiring.route_paste(SECRET).unwrap();
        let input = wiring.route_key(&key(KeyCode::Esc)).unwrap();
        assert_eq!(state.update(input, 0), vec![CapEffect::ForgetKey]);
        assert!(state.view().secret.is_none());

        let mut state = at_the_field("EXAMPLE_API_KEY");
        let effects = state.update(CapInput::Close, 0);
        assert_eq!(effects[0], CapEffect::ForgetKey);
    }

    #[test]
    fn only_the_request_that_saves_a_key_gets_it() {
        let mut wiring = CapabilitiesWiring::default();
        wiring.route_paste(&format!("  {SECRET}\n")).unwrap();
        for effect in [
            CapEffect::ForgetKey,
            CapEffect::ReadSetup {
                profile: String::new(),
                op_id: 1,
                toolset: "web".into(),
            },
        ] {
            assert!(wiring.take(&effect).is_none());
        }
        assert_eq!(wiring.secret_len(), SECRET.len());
        wiring.forget();
        assert_eq!(wiring.secret_len(), 0);
        let save = CapEffect::SaveKey {
            profile: String::new(),
            op_id: 1,
            toolset: "web".into(),
            key: "EXAMPLE_API_KEY".into(),
        };
        assert!(wiring.take(&save).is_none(), "an empty field has nothing");
    }
}
