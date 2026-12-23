//! Whether somebody typed in a text field, or it only holds what it was given.

use std::collections::HashMap;

use gpui_kit::component::input::InputState;
use gpui_kit::{App, Entity, EntityId, SharedString, Window};

/// What each field was last given. One that still holds it wasn't typed in
/// here, so it follows what another window or program makes of its setting,
/// and never overrules it.
#[derive(Default)]
pub(super) struct Given(HashMap<EntityId, Held>);

struct Held {
    /// The setting it was given.
    setting: String,
    /// What the field made of it.
    text: SharedString,
}

impl Given {
    /// Shows what the setting of `field` is `now`, unless something else was
    /// typed there. A field that is new has been given it already.
    pub(super) fn follow(&mut self, field: &Entity<InputState>, now: &str, window: &mut Window, cx: &mut App) {
        let text = field.read(cx).value();
        if let Some(held) = self.0.get(&field.entity_id()) {
            if held.setting == now {
                return;
            }
            if text != now {
                if text != held.text {
                    return;
                }
                field.update(cx, |i, cx| i.set_value(now.to_owned(), window, cx));
            }
        }
        let text = field.read(cx).value();
        self.0.insert(field.entity_id(), Held { setting: now.to_owned(), text });
    }

    pub(super) fn untouched(&self, field: &Entity<InputState>, cx: &App) -> bool {
        self.0.get(&field.entity_id()).is_some_and(|held| held.text == field.read(cx).value())
    }

    /// What was typed in `field` is its setting now.
    pub(super) fn keep(&mut self, field: &Entity<InputState>, cx: &App) {
        if let Some(held) = self.0.get_mut(&field.entity_id()) {
            held.text = field.read(cx).value();
        }
    }
}
