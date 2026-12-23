//! The key to the band: what each mark on it stands for, and what the writer
//! may want to change while looking at it.

use gpui_kit::base::POPUP_PRIORITY;
use gpui_kit::{
    AnyElement, Context, Div, FocusHandle, InteractiveElement, IntoElement, ParentElement, Role, Stateful,
    StatefulInteractiveElement, Styled, Window, anchored, canvas, deferred, div, point, prelude::*, px,
};

use ruqoku_core::i18n;
use ruqoku_core::keymap::Platform;
use ruqoku_core::settings::BandHeight;
use ruqoku_editor::Translate;
use ruqoku_editor::keymap::context::CHOOSER;

use super::marks::Arc;
use super::paint::Brush;
use super::strip::Band;
use crate::actions::ChooserCancel;
use crate::scale::TypeScale;
use crate::settings_page::{look, update_settings};
use crate::theme::Chrome;
use crate::widgets;
use crate::workspace::{Workspace, WorkspaceEvent};

const WIDTH: f32 = 296.0;
/// What the key keeps from the band and from the window's edge.
const AWAY: f32 = 8.0;

type Sample = fn(&mut Brush<'_>, &Chrome);

/// The marks in the order a reader meets them, each drawn as the band does it
/// on a piece of the band.
const MARKS: [(&str, Sample); 9] = [
    ("band.key_narration", |b, c| {
        for (x, height) in [(8.0, 22.0), (17.0, 14.0), (26.0, 22.0)] {
            b.bar((x, 4.0), 5.0, height, 0.0, c, 1.0);
        }
    }),
    ("band.key_dialogue", |b, c| {
        for (x, height) in [(8.0, 22.0), (17.0, 10.0), (26.0, 17.0)] {
            b.bar((x, 4.0), 5.0, 0.0, height, c, 1.0);
        }
    }),
    ("band.key_to_go", |b, c| b.dashes(4.0, 42.0, 14.0, c.obi_ink.opacity(0.62))),
    ("band.key_thread", |b, c| {
        b.arc(Arc { a: 8.0, b: 38.0, height: 13.5 }, 24.0, 1.5, c.obi_ink);
        b.disc(8.0, 24.0, 3.0, c.obi_ink);
        b.disc(38.0, 24.0, 3.0, c.obi_ink);
    }),
    ("band.key_open_thread", |b, c| {
        b.rect(22.25, 15.0, 1.5, 13.0, c.obi_ink);
        b.ring(23.0, 10.0, 4.5, c.obi, 1.5, c.obi_ink);
    }),
    ("band.key_revision", |b, c| b.triangle([(17.0, 10.0), (29.0, 10.0), (23.0, 21.0)], c.obi_ink)),
    ("band.key_in_view", |b, c| b.framed([6.0, 4.0, 34.0, 22.0], 3.0, c.obi_frame, 1.5, c.obi_ink)),
    ("band.key_name", |b, c| {
        for (x, height) in [(6.0, 18.0), (28.0, 18.0), (36.0, 12.0)] {
            b.rect(x, 8.0, 5.0, height, c.obi_ink.opacity(0.25));
        }
        b.rect(17.0, 8.0, 5.0, 14.0, c.obi_ink);
        b.disc(19.5, 3.5, 2.5, c.obi_ink);
    }),
    ("band.key_caret", |b, c| {
        b.rect(21.0, 2.0, 5.0, 26.0, c.bg);
        b.rect(22.0, 3.0, 3.0, 24.0, c.accent);
    }),
];

impl Band {
    pub(super) fn open_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        (self.key, self.pointer) = (Some(focus), None);
        cx.notify();
    }

    /// Takes the key away, for what `next` opens in its place or to go back to
    /// the text.
    fn close_key(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
        next: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
    ) {
        if self.key.take().is_some() {
            cx.notify();
            self.on_workspace(window, cx, move |ws, window, cx| {
                ws.restore_focus(window, cx);
                next(ws, window, cx);
            });
        }
    }

    /// The key over the band, `height` tall, on the side the spine is on. A
    /// press anywhere else puts it away.
    pub(super) fn render_key(
        &self,
        height: f32,
        c: &Chrome,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let focus = self.key.clone()?;
        let room = window.viewport_size();
        let card = self.key_card(&focus, c, window, cx);
        let card = card
            .absolute()
            .bottom(px(height + AWAY))
            .when_else(self.seen.right, |d| d.right(px(AWAY)), |d| d.left(px(AWAY)))
            .max_h((room.height - px(height + 2.0 * AWAY)).max(px(0.0)));
        let veil = div()
            .id("band-key-backdrop")
            .debug_selector(|| "band-key-backdrop".into())
            .occlude()
            .relative()
            .w(room.width)
            .h(room.height)
            .on_any_mouse_down(cx.listener(|b, _, window, cx| {
                window.prevent_default();
                b.close_key(window, cx, |_, _, _| {});
            }))
            .child(card);
        let over = anchored().position(point(px(0.0), px(0.0))).snap_to_window().child(veil);
        Some(div().absolute().child(deferred(over).with_priority(POPUP_PRIORITY)).into_any_element())
    }

    fn key_card(
        &self,
        focus: &FocusHandle,
        c: &Chrome,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let lang = cx.lang();
        let mac = widgets::key_platform(cx) == Platform::Mac;
        let book = self.book();
        let chars = i18n::format_int(book.map_or(0, |b| b.bar_chars));
        let marks = MARKS.into_iter().map(|(key, sample)| {
            let words = match key {
                "band.key_narration" => lang.t_args(key, &[("n", &chars)]),
                "band.key_name" if mac => lang.t("band.key_name_mac"),
                _ => lang.t(key),
            };
            let words = div().flex_1().min_w_0().child(words);
            div().flex().items_center().gap(px(12.0)).child(piece(sample, c)).child(words)
        });
        let marks: Vec<Div> = marks.collect();
        let leaf = book.is_some_and(|b| !b.plan.whole).then(|| {
            div().ui_small().text_color(c.muted).child(lang.t("band.key_laid_open"))
        });
        let (tall, heights) = (super::tall(window, cx), [
            (BandHeight::Full, lang.t("look.band_full"), true),
            (BandHeight::Low, lang.t("look.band_low"), true),
            (BandHeight::Slim, lang.t("look.band_slim"), true),
        ]);
        let heights = widgets::wide_choices("band-key-height", heights, tall, cx, |_, tall, _, cx| {
            update_settings(cx, |s| s.band_height = Some(tall));
        });
        let heading = |key: &str| widgets::section_label(lang.t(key), c);
        let look = widgets::text_link("band-key-look", lang.t("band.key_look"), c)
            .debug_selector(|| "band-key-look".into())
            .ui_small()
            .mr(px(-6.0))
            .on_click(cx.listener(|b, _, window, cx| {
                b.close_key(window, cx, |_, _, cx| cx.emit(WorkspaceEvent::OpenLook));
            }));
        let statistics = widgets::text_link("band-key-statistics", lang.t("cmd.open_statistics"), c)
            .debug_selector(|| "band-key-statistics".into())
            .on_click(cx.listener(|b, _, window, cx| {
                b.close_key(window, cx, |ws, window, cx| ws.toggle_statistics(window, cx));
            }));
        let targets = widgets::text_link("band-key-targets", lang.t("stats.configure_targets"), c)
            .debug_selector(|| "band-key-targets".into())
            .on_click(cx.listener(|b, _, window, cx| {
                b.close_key(window, cx, |_, _, cx| cx.emit(WorkspaceEvent::OpenTargets));
            }));
        let card = div()
            .id("band-key")
            .debug_selector(|| "band-key".into())
            .role(Role::Dialog)
            .aria_label(lang.t("band.key"))
            .key_context(CHOOSER)
            .track_focus(focus)
            .on_action(cx.listener(|b, _: &ChooserCancel, window, cx| b.close_key(window, cx, |_, _, _| {})))
            .occlude()
            .overflow_y_scroll();
        widgets::lifted(card, c)
            .w(px(WIDTH))
            .px(px(16.0))
            .py(px(14.0))
            .flex()
            .flex_col()
            .gap(px(5.0))
            .ui_body()
            .line_height(px(21.0))
            .child(heading("band.key"))
            .children(marks)
            .children(leaf)
            .child(div().flex_none().h(px(1.0)).my(px(6.0)).bg(c.border))
            .child(div().flex().items_center().justify_between().child(heading("look.themes")).child(look))
            .child(look::shelf(cx))
            .child(look::brightness(cx))
            .child(heading("look.band_height").mt(px(6.0)))
            .child(heights)
            .child(div().flex().flex_wrap().gap(px(6.0)).mt(px(4.0)).ml(px(-6.0)).child(statistics).child(targets))
    }
}

/// A piece of the band with a mark on it.
fn piece(sample: Sample, c: &Chrome) -> Div {
    let ink = c.clone();
    let mark = canvas(
        |_, _, _| {},
        move |bounds, _, window, _| sample(&mut Brush { corner: bounds.origin, window }, &ink),
    );
    div().flex_none().w(px(46.0)).h(px(30.0)).rounded(px(2.0)).bg(c.obi).child(mark.size_full())
}
