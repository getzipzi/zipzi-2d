//! Coalesced layout persistence, including shutdown flushing.
use super::*;
use std::{sync::mpsc, thread, time::Duration};

/// Serialize persistence off the UI thread and coalesce a resize/drag burst.
/// Dropping the writer flushes the last layout before joining its worker.
pub(super) struct LayoutWriter {
    sender: Option<mpsc::Sender<LayoutConfig>>,
    worker: Option<thread::JoinHandle<()>>,
    #[cfg(test)]
    test_store: Option<(zipzi_editor_core::ConfigStore, bool)>,
}
impl LayoutWriter {
    #[cfg(test)]
    pub(super) fn new_sync(
        store: zipzi_editor_core::ConfigStore,
        unified: bool,
    ) -> (Self, async_channel::Receiver<String>) {
        let (_, errors) = async_channel::unbounded();
        (
            Self {
                sender: None,
                worker: None,
                test_store: Some((store, unified)),
            },
            errors,
        )
    }
    pub(super) fn new(
        store: zipzi_editor_core::ConfigStore,
        unified: bool,
    ) -> (Self, async_channel::Receiver<String>) {
        let (sender, receiver) = mpsc::channel::<LayoutConfig>();
        let (errors, error_receiver) = async_channel::unbounded();
        let worker = thread::spawn(move || {
            while let Ok(first) = receiver.recv() {
                let mut pending = HashMap::from([(first.workspace, first)]);
                let closed = loop {
                    match receiver.recv_timeout(Duration::from_millis(150)) {
                        Ok(next) => {
                            pending.insert(next.workspace, next);
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => break false,
                        Err(mpsc::RecvTimeoutError::Disconnected) => break true,
                    }
                };
                for (workspace, latest) in pending {
                    if let Err(error) =
                        store.write(layout::config_file(workspace, unified), &latest)
                    {
                        let _ = errors.try_send(error.to_string());
                    }
                }
                if closed {
                    break;
                }
            }
        });
        (
            Self {
                sender: Some(sender),
                worker: Some(worker),
                #[cfg(test)]
                test_store: None,
            },
            error_receiver,
        )
    }
    pub(super) fn save(&self, config: LayoutConfig) -> anyhow::Result<()> {
        #[cfg(test)]
        if let Some((store, unified)) = &self.test_store {
            return store.write(layout::config_file(config.workspace, *unified), &config);
        }
        self.sender
            .as_ref()
            .unwrap()
            .send(config)
            .map_err(|_| anyhow::anyhow!("Layout persistence worker stopped"))
    }
}
impl Drop for LayoutWriter {
    fn drop(&mut self) {
        self.sender.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
