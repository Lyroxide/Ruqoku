//! A document open for editing, shared by every view of it (AR-20).

use std::sync::Arc;

use gpui_kit::{Context, EventEmitter};

use ruqoku_core::assists::AssistConfig;
use ruqoku_core::buffer::{Buffer, Delta};
use ruqoku_core::doc::Document;
use ruqoku_core::export::Site;
use ruqoku_core::history::Sequence;
use ruqoku_core::project::ItemId;

/// What the settings and the project decide for one document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocConfig {
    pub assist: AssistConfig,
    /// Closing brackets watched by the `。」` warning, or empty when it is off (TA-13).
    pub warn_closing: Vec<char>,
    /// Apply indentation to pasted paragraphs (TA-12).
    pub indent_pasted: bool,
    /// The project's posting sites, for the ruby advisory (RB-5).
    pub sites: Vec<Site>,
}

impl Default for DocConfig {
    fn default() -> Self {
        DocConfig {
            assist: AssistConfig::default(),
            warn_closing: vec!['」', '』'],
            indent_pasted: false,
            sites: Vec::new(),
        }
    }
}

/// The text changes only through [`DocModel::edit`], so that every view of
/// the document hears of each change; its title and configuration change
/// only through their setters, which re-render the views.
pub struct DocModel {
    item: ItemId,
    title: String,
    buffer: Buffer,
    config: DocConfig,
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
    /// A document numbering its undo steps from its project's `sequence` (ED-53).
    pub fn new(
        item: ItemId,
        title: impl Into<String>,
        doc: Document,
        read_only: bool,
        config: DocConfig,
        sequence: Sequence,
    ) -> Self {
        DocModel { item, title: title.into(), buffer: Buffer::new(doc, read_only, sequence), config }
    }

    pub fn item(&self) -> &ItemId {
        &self.item
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn config(&self) -> &DocConfig {
        &self.config
    }

    pub fn buffer(&self) -> &Buffer {
        &self.buffer
    }

    pub fn doc(&self) -> &Document {
        self.buffer.doc()
    }

    /// The title shown for the document, after a rename (ED-38).
    pub fn set_title(&mut self, title: String, cx: &mut Context<Self>) {
        if self.title != title {
            self.title = title;
            cx.notify();
        }
    }

    /// The document's configuration, after a change to the settings, the
    /// project's settings or where the document is.
    pub fn set_config(&mut self, config: DocConfig, cx: &mut Context<Self>) {
        if self.config != config {
            self.config = config;
            cx.notify();
        }
    }

    /// Ends the open typing group: caret movement, focus change (ED-29).
    pub fn close_group(&mut self) {
        self.buffer.close_group();
    }

    /// Links the steps recorded from now on into `group` (ED-53).
    pub fn set_group(&mut self, group: Option<ruqoku_core::history::Group>) {
        self.buffer.set_group(group);
    }

    pub fn retag_group(&mut self, id: u64, members: u32) {
        self.buffer.retag_group(id, members);
    }

    /// Replaces the text from outside its own editing — a split, a merge,
    /// a restored snapshot, a reload — with a fresh history (ED-54).
    pub fn reset(&mut self, doc: Document, cx: &mut Context<Self>) {
        self.edit(cx, |b| b.reset(doc));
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
