use std::sync::Arc;

use gpui_kit::{AppContext, Context, Task};
use ruqoku_core::doc::Paragraph;
use ruqoku_text::Engine;

use super::EditorView;
use super::geom::Geom;
use super::rows::RowRef;

const BATCH_BYTES: usize = 1 << 18;
const ROW_OVERHEAD_BYTES: usize = 128;

#[derive(Default)]
pub(super) struct Ahead {
    measuring: Option<Task<()>>,
    measured: Vec<Measured>,
}

struct Measured {
    row: usize,
    para: Arc<Paragraph>,
    extent: f32,
}

enum MeasuredAs {
    Text,
    Title,
    NoText,
}

impl EditorView {
    pub(super) fn measure_ahead(&mut self, g: &Geom, engine: &Arc<Engine>, cx: &mut Context<Self>) -> bool {
        if self.keeps_its_place() {
            self.take_measured();
        }
        if self.ahead.measuring.is_some() || !self.ahead.measured.is_empty() {
            return !self.ahead.measured.is_empty();
        }
        let (mut batch, mut bytes) = (Vec::new(), 0);
        while bytes < BATCH_BYTES
            && let Some(row) = self.rows.start_measuring_next()
        {
            bytes += ROW_OVERHEAD_BYTES;
            if !self.rows.is_unlaid(row) {
                continue;
            }
            let para = self.rows.row(row).para.clone();
            bytes += para.text.len();
            let (kind, beside) = match self.rows.locate(row) {
                RowRef::Para(..) => (MeasuredAs::Text, 0.0),
                RowRef::Heading(src) if g.show_title && !para.text.trim().is_empty() => {
                    (MeasuredAs::Title, g.boundary_gap_before(src) + g.style.pitch)
                }
                RowRef::Heading(src) => (MeasuredAs::NoText, g.boundary_gap_before(src)),
            };
            batch.push((kind, Measured { row, para, extent: beside }));
        }
        if batch.is_empty() {
            self.rows.measuring_done();
            return self.rows.has_unmeasured();
        }
        let (engine, text, title) = (engine.clone(), g.style.clone(), g.title_style.clone());
        let wanted = Arc::new(());
        let still_wanted = Arc::downgrade(&wanted);
        let measured = cx.background_spawn(async move {
            let measure = |(kind, mut m): (MeasuredAs, Measured)| {
                m.extent += match kind {
                    MeasuredAs::Text => engine.measure_extent(&m.para, &text),
                    MeasuredAs::Title => engine.measure_extent(&m.para, &title),
                    MeasuredAs::NoText => 0.0,
                };
                m
            };
            batch.into_iter().take_while(|_| still_wanted.strong_count() > 0).map(measure).collect()
        });
        self.ahead.measuring = Some(cx.spawn(async move |this, cx| {
            let measured = measured.await;
            drop(wanted);
            this.update(cx, |this, cx| {
                this.ahead.measured = measured;
                this.ahead.measuring = None;
                cx.notify();
            })
            .ok();
        }));
        false
    }

    fn take_measured(&mut self) {
        let measured = std::mem::take(&mut self.ahead.measured);
        let anchor = self.anchor_row().filter(|_| !measured.is_empty()).map(|a| (a, self.rows.start(a)));
        for Measured { row, para, extent } in measured {
            if row < self.rows.len() && self.rows.is_unlaid(row) && Arc::ptr_eq(&self.rows.row(row).para, &para) {
                self.rows.set_measured(row, extent);
                if !self.comp_rows.contains(&row) {
                    self.rows.set_extent(row, extent);
                }
            }
        }
        if let Some((a, start)) = anchor {
            self.move_on(self.rows.start(a) - start);
        }
        if self.ahead.measuring.is_none() {
            self.rows.measuring_done();
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{TestAppContext, WindowHandle, px, size};
    use ruqoku_core::doc::{Paragraph, Pos};
    use ruqoku_core::edit::InsertMode;
    use ruqoku_core::history::{Selection, Sequence, StepKind};
    use ruqoku_core::notation;
    use ruqoku_core::project::{ItemId, WritingMode};
    use ruqoku_core::settings::AppSettings;

    use super::*;
    use crate::config::EditorConfig;
    use crate::model::{DocConfig, DocModel};
    use crate::view::ScrollPos;

    const PARAGRAPHS: usize = 6000;

    fn paragraph(i: usize) -> String {
        format!("　第{i}夜、こんな｜夢《ゆめ》を見た。{}", "腕組をして枕元に坐っていると、".repeat(i % 7))
    }

    fn check(window: &WindowHandle<EditorView>, cx: &mut TestAppContext) {
        window
            .update(cx, |v, _, cx| {
                assert_eq!(v.rows.next_unlaid(0), None);
                let (g, engine) = (v.geom.clone().unwrap(), cx.global::<EditorConfig>().engine().clone());
                for row in 0..v.rows.len() {
                    let measured = v.rows.extent(row);
                    v.layout_row(row, &g, &engine, cx);
                    assert_eq!(v.rows.extent(row), measured, "row {row}");
                }
            })
            .unwrap();
    }

    #[gpui::test]
    fn blank_lines_put_in_at_the_top_and_taken_out_again_leave_every_row_measured(cx: &mut TestAppContext) {
        let model = cx.update(|cx| {
            let fonts = ruqoku_text::FontRegistry::bundled().unwrap();
            cx.set_global(EditorConfig::new(AppSettings::default(), fonts.into()));
            crate::keymap::install_defaults(cx);
            let doc = notation::read_document(&format!("{}\n{}", "\n".repeat(5000), paragraph(6)));
            cx.new(|_| DocModel::new(ItemId::parse("a").unwrap(), "", doc, false, DocConfig::default(), Sequence::new()))
        });
        let docs = vec![model.clone()];
        let window = cx.open_window(size(px(800.0), px(600.0)), move |window, cx| {
            EditorView::with_sources(docs, WritingMode::Vertical, window, cx)
        });
        cx.run_until_parked();
        check(&window, cx);
        let (at, broken) = (Pos::new(0, 0), [Paragraph::new(""), Paragraph::new("")]);
        for i in 0..12 {
            model.update(cx, |m, cx| {
                m.edit(cx, |b| b.replace(StepKind::Paste, at..at, &broken, InsertMode::Paste, Selection::caret(at)));
            });
            if i % 3 == 0 {
                cx.run_until_parked();
            }
        }
        cx.run_until_parked();
        check(&window, cx);
        for _ in 0..12 {
            model.update(cx, |m, cx| {
                m.edit(cx, |b| b.undo());
            });
        }
        cx.run_until_parked();
        check(&window, cx);
    }

    #[gpui::test]
    fn all_rows_are_measured_without_a_key_pressed_and_the_text_in_view_stays(cx: &mut TestAppContext) {
        let models: Vec<_> = cx.update(|cx| {
            let fonts = ruqoku_text::FontRegistry::bundled().unwrap();
            cx.set_global(EditorConfig::new(AppSettings::default(), fonts.into()));
            crate::keymap::install_defaults(cx);
            let text: Vec<String> = (0..PARAGRAPHS).map(paragraph).collect();
            let models = [("a", "夢十夜"), ("b", "")].map(|(id, title)| {
                let doc = notation::read_document(&text.join("\n"));
                let id = ItemId::parse(id).unwrap();
                cx.new(|_| DocModel::new(id, title, doc, false, DocConfig::default(), Sequence::new()))
            });
            models.into()
        });
        let bytes = models[0].read_with(cx, |m, _| m.doc().paragraphs().iter().map(|p| p.text.len()).sum::<usize>());
        assert!(bytes > BATCH_BYTES);
        let docs = models.clone();
        let window = cx.open_window(size(px(800.0), px(600.0)), move |window, cx| {
            EditorView::with_sources(docs, WritingMode::Vertical, window, cx)
        });
        cx.run_until_parked();
        check(&window, cx);

        let (at, new) = (Pos::new(3, 0), PARAGRAPHS / 2);
        window.update(cx, |v, _, cx| v.scroll_to(ScrollPos { src: 1, para: 100, into: 0.5 }, cx)).unwrap();
        cx.run_until_parked();
        let seen = window.update(cx, |v, _, _| v.scroll_pos()).unwrap();
        models[0].update(cx, |m, cx| {
            let paras: Vec<_> = (0..new).map(|i| Paragraph::new(paragraph(i + 1).as_str())).collect();
            m.edit(cx, |b| b.replace(StepKind::Paste, at..at, &paras, InsertMode::Paste, Selection::caret(at)));
        });
        cx.run_until_parked();
        let still = window.update(cx, |v, _, _| v.scroll_pos()).unwrap();
        assert_eq!((still.src, still.para), (1, seen.para));
        assert!((still.into - seen.into).abs() < 0.01, "{seen:?} {still:?}");
        check(&window, cx);

        cx.simulate_window_resize(window.into(), size(px(800.0), px(450.0)));
        cx.run_until_parked();
        check(&window, cx);
    }
}
