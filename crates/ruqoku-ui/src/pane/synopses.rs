//! The synopses that stand in the margin at the head of the texts a pane
//! shows.

use std::collections::{HashMap, HashSet};

use gpui_kit::{AppContext, Context, SharedString, Task};

use ruqoku_core::project::{ItemId, PlainFile, TextKind};

use super::Pane;

/// Up to this many are read before the text is drawn, which then has its
/// margin from the start. The many of a long text come as they are read.
const AT_ONCE: usize = 8;

#[derive(Default)]
pub(super) struct Synopses {
    /// Of the documents shown, empty where there is none, and of any other
    /// that got a new one since.
    known: HashMap<ItemId, SharedString>,
    reading: Option<Task<()>>,
}

impl Synopses {
    /// Takes what was read in the background. One that changed meanwhile is
    /// already known, and newer than its file was.
    fn take(&mut self, read: Vec<(ItemId, SharedString)>) {
        for (id, text) in read {
            self.known.entry(id).or_insert(text);
        }
    }
}

fn read(files: Vec<(ItemId, PlainFile)>) -> Vec<(ItemId, SharedString)> {
    let read = |(id, file): (ItemId, PlainFile)| {
        let text = file.read().unwrap_or_else(|e| {
            tracing::warn!(item = %id, error = %e, "a synopsis could not be read");
            String::new()
        });
        (id, SharedString::from(text))
    };
    files.into_iter().map(read).collect()
}

impl Pane {
    /// Gives the editor the synopsis of each document it shows, and reads
    /// those it hasn't had yet.
    pub(super) fn feed_synopses(&mut self, cx: &mut Context<Self>) {
        let items = self.source_items(cx);
        let shown: HashSet<&ItemId> = items.iter().collect();
        self.synopses.known.retain(|id, _| shown.contains(id));
        let files: Vec<(ItemId, PlainFile)> = {
            let p = self.project.read(cx).project();
            let unread = items.iter().filter(|id| !self.synopses.known.contains_key(*id));
            unread.map(|id| (id.clone(), p.plain_file(id, TextKind::Synopsis))).collect()
        };
        self.synopses.reading = None;
        if files.len() <= AT_ONCE {
            self.synopses.known.extend(read(files));
        } else {
            let read = cx.background_spawn(async move { read(files) });
            self.synopses.reading = Some(cx.spawn(async move |this, cx| {
                let read = read.await;
                let _ = this.update(cx, |this, cx| {
                    this.synopses.take(read);
                    this.show_synopses(cx);
                });
            }));
        }
        self.show_synopses(cx);
    }

    /// The writer, or an undo, changed the synopsis of `id`. It is kept
    /// whatever the pane shows: from the cards it may go back to the text it
    /// had before.
    pub(super) fn synopsis_changed(&mut self, id: &ItemId, text: &str, cx: &mut Context<Self>) {
        self.synopses.known.insert(id.clone(), SharedString::from(text.to_owned()));
        if self.source_items(cx).contains(id) {
            self.show_synopses(cx);
        }
    }

    fn show_synopses(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor().cloned() else { return };
        let known = &self.synopses.known;
        let of = |id: &ItemId| known.get(id).filter(|text| !text.trim().is_empty()).cloned();
        let synopses: Vec<Option<SharedString>> = self.source_items(cx).iter().map(of).collect();
        editor.update(cx, |e, cx| e.set_synopses(synopses, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruqoku_core::project::{ItemKind, Place};

    #[gpui_kit::test]
    fn the_margin_has_the_synopsis_as_it_stands(cx: &mut gpui_kit::TestAppContext) {
        let (_dir, window, id) = crate::toolbar::testing::opened(cx);
        let (pane, project) =
            window.update(cx, |ws, _, _| (ws.active_pane().clone(), ws.project().clone())).unwrap();
        let known = |cx: &mut gpui_kit::TestAppContext| {
            pane.read_with(cx, |p, _| p.synopses.known.get(&id).map(|text| text.to_string()))
        };
        assert_eq!(known(cx).as_deref(), Some(""), "read, and there is none");
        for text in ["朝の駅で会う。", "夜の駅で会う。", ""] {
            project.update(cx, |m, cx| m.save_plain(&id, TextKind::Synopsis, text, cx));
            cx.run_until_parked();
            assert_eq!(known(cx).as_deref(), Some(text));
        }

        let other = project.update(cx, |m, cx| {
            let parent = m.project().manifest().manuscript.clone();
            m.command(cx, |p| p.create_item(ItemKind::Text, "B", Place::LastIn(parent))).unwrap()
        });
        window.update(cx, |ws, window, cx| ws.open_in(0, &other, true, window, cx)).unwrap();
        cx.run_until_parked();
        assert_eq!(known(cx), None, "only the documents shown are kept");
    }

    #[gpui_kit::test]
    fn a_synopsis_written_on_a_card_is_in_the_margin_afterwards(cx: &mut gpui_kit::TestAppContext) {
        let (_dir, window, id) = crate::toolbar::testing::opened(cx);
        let (pane, project) =
            window.update(cx, |ws, _, _| (ws.active_pane().clone(), ws.project().clone())).unwrap();
        let folder = project.read_with(cx, |m, _| m.project().manifest().manuscript.clone());
        window
            .update(cx, |_, window, cx| pane.update(cx, |p, cx| p.open_cards(vec![folder], window, cx)))
            .unwrap();
        cx.run_until_parked();
        assert!(pane.read_with(cx, |p, _| p.editor().is_none()), "the cards take the text's place");
        project.update(cx, |m, cx| m.save_plain(&id, TextKind::Synopsis, "朝の駅で会う。", cx));
        window.update(cx, |ws, window, cx| ws.open_in(0, &id, true, window, cx)).unwrap();
        cx.run_until_parked();
        let known = pane.read_with(cx, |p, _| p.synopses.known.get(&id).map(|text| text.to_string()));
        assert_eq!(known.as_deref(), Some("朝の駅で会う。"));
    }

    #[test]
    fn a_synopsis_changed_while_it_was_read_stays_as_changed() {
        let [changed, other] = ["a", "b"].map(|id| ItemId::parse(id).unwrap());
        let mut s = Synopses::default();
        s.known.insert(changed.clone(), "朝".into());
        s.take(vec![(changed.clone(), "夜".into()), (other.clone(), "昼".into())]);
        assert_eq!([&changed, &other].map(|id| s.known[id].to_string()), ["朝", "昼"]);
    }
}
