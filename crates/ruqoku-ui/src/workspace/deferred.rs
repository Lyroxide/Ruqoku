//! What has to be read before there is anything to save: documents to take a
//! snapshot of, to merge or to duplicate, pictures dropped on a memo, and the
//! memos a deleted one goes back among. The save queue can't wait for these,
//! so closing does.

use std::path::{Path, PathBuf};

use async_channel::Receiver;
use gpui_kit::{App, Task};

struct Work {
    reads: PathBuf,
    /// Closes when the work is over. Nothing is ever sent.
    over: Receiver<()>,
    _task: Task<()>,
}

/// Work that is held until it is over. Waiting for it doesn't take it away,
/// so a window that stays open after all still gets what was asked for.
#[derive(Default)]
pub(crate) struct Deferred(Vec<Work>);

impl Deferred {
    /// Holds `work`, which reads the file `reads`. What is returned closes
    /// when it is over.
    pub fn add(&mut self, reads: PathBuf, work: Task<()>, cx: &App) -> Receiver<()> {
        self.0.retain(|w| !w.over.is_closed());
        let (under_way, over) = async_channel::bounded(1);
        let task = cx.spawn(async move |_| {
            work.await;
            drop(under_way);
        });
        self.0.push(Work { reads, over: over.clone(), _task: task });
        over
    }

    /// The files that are still being read.
    pub fn under_way(&self) -> impl Iterator<Item = &Path> {
        self.0.iter().filter(|w| !w.over.is_closed()).map(|w| w.reads.as_path())
    }

    /// One for each work under way, which closes when it is over.
    pub fn waits(&self) -> Vec<Receiver<()>> {
        self.0.iter().map(|w| w.over.clone()).collect()
    }
}
