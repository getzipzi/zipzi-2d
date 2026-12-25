//! Coalesced layout persistence, including shutdown flushing.
use super::*;
use std::{sync::mpsc, thread, time::Duration};

enum Operation {
    Save(LayoutConfig),
    Remove(LayoutId),
}
impl Operation {
    fn id(&self) -> LayoutId {
        match self {
            Self::Save(config) => config.id,
            Self::Remove(id) => *id,
        }
    }

    fn apply(self, store: &zipzi_editor_core::ConfigStore) -> anyhow::Result<()> {
        let file = layout::config_file(self.id());
        match self {
            Self::Save(config) => store.write(&file, &config),
            Self::Remove(_) => match std::fs::remove_file(store.root().join(file)) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e.into()),
            },
        }
    }
}

/// Serialize persistence off the UI thread and coalesce a resize/drag burst.
/// Dropping the writer flushes the last layout before joining its worker.
pub(super) struct LayoutWriter {
    sender: Option<mpsc::Sender<Operation>>,
    worker: Option<thread::JoinHandle<()>>,
    #[cfg(test)]
    test_store: Option<zipzi_editor_core::ConfigStore>,
}
impl LayoutWriter {
    #[cfg(test)]
    pub(super) fn new_sync(
        store: zipzi_editor_core::ConfigStore,
    ) -> (Self, async_channel::Receiver<String>) {
        let (_, errors) = async_channel::unbounded();
        (
            Self {
                sender: None,
                worker: None,
                test_store: Some(store),
            },
            errors,
        )
    }
    pub(super) fn new(
        store: zipzi_editor_core::ConfigStore,
    ) -> (Self, async_channel::Receiver<String>) {
        let (sender, receiver) = mpsc::channel::<Operation>();
        let (errors, error_receiver) = async_channel::unbounded();
        let worker = thread::spawn(move || {
            while let Ok(first) = receiver.recv() {
                let mut pending = HashMap::from([(first.id(), first)]);
                let closed = loop {
                    match receiver.recv_timeout(Duration::from_millis(150)) {
                        Ok(next) => {
                            pending.insert(next.id(), next);
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => break false,
                        Err(mpsc::RecvTimeoutError::Disconnected) => break true,
                    }
                };
                for latest in pending.into_values() {
                    if let Err(error) = latest.apply(&store) {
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
        self.enqueue(Operation::Save(config))
    }
    pub(super) fn remove(&self, id: LayoutId) -> anyhow::Result<()> {
        anyhow::ensure!(
            matches!(id, LayoutId::Named { .. }),
            "Cannot remove a built-in layout"
        );
        self.enqueue(Operation::Remove(id))
    }
    fn enqueue(&self, operation: Operation) -> anyhow::Result<()> {
        #[cfg(test)]
        if let Some(store) = &self.test_store {
            return operation.apply(store);
        }
        self.sender
            .as_ref()
            .unwrap()
            .send(operation)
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
