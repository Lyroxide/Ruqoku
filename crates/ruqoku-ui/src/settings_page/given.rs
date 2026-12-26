use std::collections::HashMap;

use gpui_kit::component::input::InputState;
use gpui_kit::{App, Entity, EntityId, SharedString, Window};

#[derive(Default)]
pub(super) struct UntypedFields(HashMap<EntityId, LastGiven>);

struct LastGiven {
    setting: String,
    shown: SharedString,
}

impl UntypedFields {
    pub(super) fn follow(&mut self, field: &Entity<InputState>, now: &str, window: &mut Window, cx: &mut App) {
        let text = field.read(cx).value();
        if let Some(given) = self.0.get(&field.entity_id()) {
            if given.setting == now {
                return;
            }
            if text != now {
                if text != given.shown {
                    return;
                }
                field.update(cx, |i, cx| i.set_value(now.to_owned(), window, cx));
            }
        }
        let shown = field.read(cx).value();
        self.0.insert(field.entity_id(), LastGiven { setting: now.to_owned(), shown });
    }

    pub(super) fn untouched(&self, field: &Entity<InputState>, cx: &App) -> bool {
        self.0.get(&field.entity_id()).is_some_and(|given| given.shown == field.read(cx).value())
    }

    pub(super) fn keep(&mut self, field: &Entity<InputState>, cx: &App) {
        if let Some(given) = self.0.get_mut(&field.entity_id()) {
            given.shown = field.read(cx).value();
        }
    }
}
