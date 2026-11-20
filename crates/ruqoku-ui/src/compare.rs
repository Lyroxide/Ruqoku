//! Two versions of a text side by side (AS-10, AS-12): a recovered text and
//! the text on disk, or mine and theirs after a change made outside Ruqoku.
//! Each row holds a paragraph of either side; paragraphs both versions share
//! sit level, and those that differ are marked. The whole of both texts is
//! shown, drawn only as rows scroll into view. From M4 the compare view of
//! §9 takes its place.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, Hsla, IntoElement, ListAlignment, ListState, ParentElement, Pixels, SharedString, Styled, div, list,
    prelude::*, px,
};

use ruqoku_core::compare::{self, Row};
use ruqoku_core::notation;

use crate::theme::Chrome;

/// Both versions' paragraphs, aligned. Aligning is a diff, so this is made
/// on the background executor (AR-21).
pub struct Aligned {
    left: Vec<SharedString>,
    right: Vec<SharedString>,
    rows: Vec<Row>,
}

impl Aligned {
    pub fn new(left: &str, right: &str) -> Aligned {
        let paras = |s: &str| -> Vec<SharedString> {
            let s = notation::normalize_line_endings(s);
            // A file ends with a line feed, which does not begin another paragraph.
            let s = s.strip_suffix('\n').unwrap_or(&s);
            s.split('\n').map(|p| SharedString::from(p.to_string())).collect()
        };
        let (left, right) = (paras(left), paras(right));
        let rows = compare::align(&left, &right);
        Aligned { left, right, rows }
    }

    /// How many rows differ.
    pub fn differences(&self) -> usize {
        self.rows.iter().filter(|r| !r.same).count()
    }
}

/// Aligned versions as shown.
pub struct Comparison {
    data: Rc<Aligned>,
    state: ListState,
}

impl Comparison {
    pub fn new(aligned: Aligned) -> Comparison {
        let state = ListState::new(aligned.rows.len(), ListAlignment::Top, px(400.0));
        Comparison { data: Rc::new(aligned), state }
    }

    pub fn differences(&self) -> usize {
        self.data.differences()
    }

    /// The two versions under their labels, `height` tall, scrolling together.
    pub fn render(&self, labels: [String; 2], height: Pixels, c: &Chrome) -> AnyElement {
        let data = self.data.clone();
        let colors = Colors { changed: c.warning.opacity(0.18), missing: c.surround.opacity(0.6), border: c.border };
        let [l, r] = labels;
        let label = |s: String| div().flex_1().min_w_0().px_2().child(s);
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().flex().gap_1().text_xs().text_color(c.muted).child(label(l)).child(label(r)))
            .child(
                div()
                    .h(height)
                    .rounded_md()
                    .border_1()
                    .border_color(c.border)
                    .overflow_hidden()
                    .child(list(self.state.clone(), move |ix, _, _| row(&data, ix, colors)).size_full()),
            )
            .into_any_element()
    }
}

#[derive(Clone, Copy)]
struct Colors {
    changed: Hsla,
    missing: Hsla,
    border: Hsla,
}

fn row(data: &Aligned, ix: usize, c: Colors) -> AnyElement {
    let Some(r) = data.rows.get(ix).copied() else { return div().into_any_element() };
    let cell = |text: Option<&SharedString>| {
        let mark = match text {
            _ if r.same => None,
            Some(_) => Some(c.changed),
            None => Some(c.missing),
        };
        div()
            .flex_1()
            .min_w_0()
            .min_h(px(20.0))
            .px_2()
            .py(px(1.0))
            .when_some(mark, |d, m| d.bg(m))
            .when_some(text.cloned(), |d, t| d.child(t))
    };
    div()
        .w_full()
        .flex()
        .text_sm()
        .child(cell(r.left.map(|i| &data.left[i])).border_r_1().border_color(c.border))
        .child(cell(r.right.map(|i| &data.right[i])))
        .into_any_element()
}
