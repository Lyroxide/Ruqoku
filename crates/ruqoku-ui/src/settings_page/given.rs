use std::collections::HashMap;

use gpui_kit::component::input::InputState;
use gpui_kit::{App, Entity, EntityId, SharedString, Window};
use ruqoku_core::project::StoreError;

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

pub(crate) struct NameField {
    pub input: Entity<InputState>,
    shown: SharedString,
}

impl NameField {
    pub fn new(input: Entity<InputState>, cx: &App) -> Self {
        let shown = input.read(cx).value();
        Self { input, shown }
    }

    pub fn follow(&mut self, name: &str, window: &mut Window, cx: &mut App) {
        if self.shown != name && self.input.read(cx).value() == self.shown {
            self.set(name, window, cx);
        }
    }

    fn set(&mut self, name: &str, window: &mut Window, cx: &mut App) {
        if self.input.read(cx).value() != name {
            self.input.update(cx, |s, cx| s.set_value(name.to_owned(), window, cx));
        }
        self.shown = self.input.read(cx).value();
    }

    pub fn commit(
        &mut self,
        now: &str,
        window: &mut Window,
        cx: &mut App,
        rename: impl FnOnce(&str, &mut App) -> Result<(), StoreError>,
    ) -> Result<(), StoreError> {
        let raw = self.input.read(cx).value();
        let typed = raw.trim();
        if raw == self.shown || raw == now || typed == now {
            self.set(now, window, cx);
            return Ok(());
        }
        let result = rename(typed, cx);
        self.set(if result.is_ok() { typed } else { now }, window, cx);
        result
    }
}
