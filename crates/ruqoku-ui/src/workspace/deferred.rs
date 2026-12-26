use std::path::{Path, PathBuf};

use async_channel::Receiver;
use gpui_kit::{App, Task};

#[derive(Clone)]
pub(crate) struct Finished(Receiver<()>);

impl Finished {
    pub async fn wait(&self) {
        let _ = self.0.recv().await;
    }

    fn is_over(&self) -> bool {
        self.0.is_closed()
    }
}

struct Work {
    reads: PathBuf,
    finished: Finished,
    _task: Task<()>,
}

#[derive(Default)]
pub(crate) struct Deferred(Vec<Work>);

impl Deferred {
    pub fn add(&mut self, reads: PathBuf, work: Task<()>, cx: &App) -> Finished {
        self.0.retain(|w| !w.finished.is_over());
        let (under_way, finished) = async_channel::bounded(1);
        let finished = Finished(finished);
        let task = cx.spawn(async move |_| {
            work.await;
            drop(under_way);
        });
        self.0.push(Work { reads, finished: finished.clone(), _task: task });
        finished
    }

    pub fn under_way(&self) -> impl Iterator<Item = &Path> {
        self.0.iter().filter(|w| !w.finished.is_over()).map(|w| w.reads.as_path())
    }

    pub fn waits(&self) -> Vec<Finished> {
        self.0.iter().map(|w| w.finished.clone()).collect()
    }
}
