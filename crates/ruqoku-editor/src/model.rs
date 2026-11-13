//! A document open for editing, shared by every view of it (AR-20).

use std::sync::Arc;

use gpui_kit::{Context, EventEmitter};

use ruqoku_core::assists::AssistConfig;
use ruqoku_core::buffer::{Buffer, Delta};
use ruqoku_core::doc::Document;

pub struct DocModel {
    pub item: String,
    pub title: String,
    pub buffer: Buffer,
    pub assist: AssistConfig,
    /// Closing brackets watched by the `。」` warning, or empty when it is off (TA-13).
    pub warn_closing: Vec<char>,
    /// Apply indentation to pasted paragraphs (TA-12).
    pub indent_pasted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocEvent {
    /// The text changed, and how: views of the document keep their positions
    /// on their text, and the session count reads it (TG-10).
    Edited(Arc<Delta>),
    /// Flush requested by the view (focus lost, AS-2).
    Flush,
}

impl EventEmitter<DocEvent> for DocModel {}

impl DocModel {
    pub fn new(
        item: impl Into<String>,
        title: impl Into<String>,
        doc: Document,
        read_only: bool,
        assist: AssistConfig,
    ) -> Self {
        let item = item.into();
        DocModel {
            buffer: Buffer::new(item.clone(), doc, read_only),
            item,
            title: title.into(),
            assist,
            warn_closing: vec!['」', '』'],
            indent_pasted: false,
        }
    }

    pub fn doc(&self) -> &Document {
        self.buffer.doc()
    }

    /// Runs an edit on the buffer. When the text changed, every view of the
    /// document and the shell's saving hear what changed (AR-20); the delta
    /// is also returned to the caller, which has heard it then.
    pub fn edit<R>(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Buffer) -> R) -> (R, Option<Arc<Delta>>) {
        let r = f(&mut self.buffer);
        let delta = self.buffer.take_delta().map(Arc::new);
        if let Some(d) = &delta {
            cx.emit(DocEvent::Edited(d.clone()));
            cx.notify();
        }
        (r, delta)
    }
}
