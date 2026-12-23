//! The names on the band: the chapters' down its height, the scenes' under
//! their lines. Each opens what it names, and has the menu the tree has for it.

use std::rc::Rc;

use gpui_kit::component::Side;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu};
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Div, Focusable, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, WeakEntity, Window, div, prelude::*, px,
};

use ruqoku_core::band::Name;
use ruqoku_core::i18n;
use ruqoku_core::project::ItemId;
use ruqoku_editor::{Translate, tategaki};

use super::paint::Drawing;
use super::strip::Band;
use crate::scale::{self, TypeScale};
use crate::tree::{OnSpine, context_menu};
use crate::widgets;
use crate::workspace::Workspace;

/// What a name on the band has round it.
const PAD: f32 = 5.0;

impl Drawing {
    /// A box that begins `x` from the binding. A context menu makes what it is
    /// put on relative, so the place is given to this and the name goes in it.
    fn off_binding(&self, x: f32, top: f32) -> Div {
        let d = div().absolute().top(px(top));
        if self.right { d.right(px(x)) } else { d.left(px(x)) }
    }
}

impl Band {
    /// The names of the chapters that have room for one: in full down the
    /// band, or only its number where the band is thin.
    pub(super) fn chapter_names(&self, d: &Drawing) -> Vec<AnyElement> {
        let c = &d.c;
        let book = d.book.clone();
        let spans = book.plan.chapters.iter().zip(book.chapters.iter()).filter(|(span, _)| span.named);
        let mut out = Vec::new();
        for (span, chapter) in spans {
            let Some(id) = &chapter.id else { continue };
            let title = SharedString::from(chapter.title.clone());
            let (ground, tip) = (c.obi_frame, title.clone());
            let name = div()
                .id(SharedString::from(format!("band-chapter-{id}")))
                .debug_selector({
                    let id = id.clone();
                    move || format!("band-chapter-{id}")
                })
                .role(Role::Button)
                .aria_label(title.clone())
                .occlude()
                .cursor_pointer()
                .flex()
                .justify_center()
                .rounded(px(2.0))
                .opacity(d.fade)
                .hover(move |s| s.bg(ground))
                .tooltip(move |w, cx| widgets::tooltip(tip.clone(), cx).build(w, cx))
                .on_click(self.opens(id));
            let (top, height) = d.rows.chapters;
            let name = if d.slim {
                let number = i18n::format_int(chapter.number);
                name.w(px(18.0)).h(px(height)).items_center().ui_count().child(number)
            } else {
                let (em, spacing) = if height < 90.0 { (scale::COUNT, 0.0) } else { (scale::BODY, 0.04) };
                let column = tategaki(title).em(em).pitch(px(20.0)).spacing(spacing).ink(c.obi_ink).columns(1);
                name.w(px(20.0)).h(px(height)).child(column.h(px(height)))
            };
            out.push(d.off_binding(span.x.round(), top).child(self.with_menu(name, id)).into_any_element());
        }
        out
    }

    /// The name of a scene, with the colour of its label. While a name is
    /// looked for it has how often that is in the scene instead.
    pub(super) fn scene_name(&self, name: &Name, d: &Drawing, cx: &App) -> AnyElement {
        let (c, lang) = (&d.c, cx.lang());
        let (scene, span) = (&d.book.scenes[name.scene], &d.book.plan.scenes[name.scene]);
        let here = d.here == Some(name.scene);
        let uses = d.uses.as_ref().map(|u| u.count_in(name.scene));
        let title = SharedString::from(scene.title.clone());
        let chars = match span.scene.target {
            0 => lang.format_chars(span.scene.chars),
            target => format!("{} / {}", i18n::format_int(span.scene.chars), lang.format_chars(target)),
        };
        let chars = match &scene.status {
            Some(status) => lang.t_args("band.scene_status", &[("chars", &chars), ("status", status)]),
            None => chars,
        };
        let tip = SharedString::from(lang.t_args("band.scene", &[("title", &scene.title), ("rest", &chars)]));
        let ground = c.obi_frame;
        let ink = match uses {
            Some(0) => c.obi_ink.opacity(if c.dark && !c.eink { 0.66 } else { 0.5 }),
            _ => c.obi_ink,
        };
        // A label's colour may be as pale or as deep as the band is.
        let dot = scene.label.filter(|_| uses.is_none()).map(|color| {
            div().flex_none().size(px(10.0)).border_1().border_color(c.obi_ink.opacity(0.5)).bg(color)
        });
        let count = uses.filter(|n| *n > 0).map(|n| div().flex_none().ui_count().child(i18n::format_int(n)));
        let words = div().min_w_0().truncate().child(title.clone());
        let id = &scene.id;
        let (top, height) = d.rows.names;
        let room = name.room + if here { 2.0 * PAD } else { 0.0 };
        let label = div()
            .id(SharedString::from(format!("band-scene-{id}")))
            .debug_selector({
                let id = id.clone();
                move || format!("band-scene-{id}")
            })
            .role(Role::Button)
            .aria_label(title)
            .aria_description(chars)
            .aria_selected(here)
            .occlude()
            .cursor_pointer()
            .h(px(height))
            .max_w(px(room.max(0.0)))
            .overflow_hidden()
            .flex()
            .items_center()
            .gap(px(PAD))
            .rounded(px(2.0))
            .map(|e| if d.slim { e.ui_count() } else { e.ui_small() })
            .text_color(ink)
            .hover(move |s| s.bg(ground))
            .when(here, |e| e.bg(ground).px(px(PAD)))
            .when(!here, |e| e.opacity(d.fade))
            // The colour is where the scene begins; the count comes after the
            // name whichever way the book goes.
            .when(d.right && uses.is_none(), |e| e.flex_row_reverse())
            .children(dot)
            .child(words)
            .children(count)
            .tooltip(move |w, cx| widgets::tooltip(tip.clone(), cx).build(w, cx))
            .on_click(self.opens(id));
        let x = span.x.round() - if here { PAD } else { 0.0 };
        d.off_binding(x, top).child(self.with_menu(label, id)).into_any_element()
    }

    /// Opens an item as a click on it in the tree does, and leaves the writer
    /// in it.
    fn opens(&self, id: &ItemId) -> impl Fn(&ClickEvent, &mut Window, &mut App) + use<> {
        let (band, id) = (self.itself().clone(), id.clone());
        move |_, window, cx| {
            let _ = band.update(cx, |b, cx| b.go_to(id.clone(), None, true, window, cx));
        }
    }

    fn with_menu(&self, name: gpui_kit::Stateful<Div>, id: &ItemId) -> impl IntoElement + use<> {
        let (ws, band, id) = (self.workspace().clone(), self.itself().clone(), id.clone());
        name.context_menu(move |menu, window, cx| item_menu(&ws, &band, &id, menu, window, cx))
    }
}

/// All that the tree offers for an item, where the panel may be closed or
/// list another folder.
pub(super) fn item_menu(
    ws: &WeakEntity<Workspace>,
    band: &WeakEntity<Band>,
    id: &ItemId,
    menu: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(this) = ws.upgrade() else { return menu };
    let open = menu.focus_handle(cx);
    let _ = band.update(cx, |b, cx| b.menu_opened(open, cx));
    let (tree, focus) = {
        let ws = this.read(cx);
        (ws.tree.downgrade(), ws.focus.clone())
    };
    let on_workspace = |f: fn(&mut Workspace, &ItemId, &mut Window, &mut Context<Workspace>)| {
        let (ws, id) = (ws.clone(), id.clone());
        Rc::new(move |window: &mut Window, cx: &mut App| {
            let _ = ws.update(cx, |ws, cx| f(ws, &id, window, cx));
        })
    };
    let on_band = OnSpine {
        open: on_workspace(|ws, id, window, cx| ws.reveal_in_tree(id, window, cx)),
        rename: on_workspace(|ws, id, window, cx| {
            ws.reveal_in_tree(id, window, cx);
            ws.tree.update(cx, |t, cx| t.rename_new(id, window, cx));
        }),
        focus,
    };
    context_menu(&tree, id, Some(&on_band), menu.check_side(Side::Right), window, cx)
}
