//! A document open for editing, shared by every view of it (AR-20).

use gpui_kit::{Context, EventEmitter};

use ruqoku_core::assists::AssistConfig;
use ruqoku_core::buffer::Buffer;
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
    /// The text changed.
    Edited,
    /// Flush requested by the view (focus lost, AS-2).
    Flush,
}

impl EventEmitter<DocEvent> for DocModel {}

impl DocModel {
    pub fn new(item: impl Into<String>, title: impl Into<String>, doc: Document, read_only: bool, assist: AssistConfig) -> Self {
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

    /// Runs an edit on the buffer; when the text changed, every view of the
    /// document and the shell's saving hear of it (AR-20).
    pub fn edit<R>(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Buffer) -> R) -> R {
        let version = self.buffer.version;
        let r = f(&mut self.buffer);
        if self.buffer.version != version {
            cx.emit(DocEvent::Edited);
            cx.notify();
        }
        r
    }
}
