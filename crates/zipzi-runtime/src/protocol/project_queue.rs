//! Bounded desktop file requests, shared by platform events and authenticated IPC.
use std::{collections::VecDeque, path::PathBuf};

pub const MAX_OPEN_PROJECTS: usize = 128;
pub const MAX_OPEN_PATH_BYTES: usize = 32 * 1024;
pub const MAX_OPEN_REQUEST_BYTES: usize = 1024 * 1024;

#[derive(Default)]
pub struct ProjectOpenQueue {
    paths: VecDeque<PathBuf>,
    bytes: usize,
    subscribers: Vec<async_channel::Sender<()>>,
}
impl ProjectOpenQueue {
    /// Register a bounded wakeup channel. The receiver drains the queue separately.
    pub fn notify_on_enqueue(&mut self, sender: async_channel::Sender<()>) {
        self.subscribers.retain(|previous| !previous.is_closed());
        if !self.paths.is_empty() {
            let _ = sender.try_send(());
        }
        self.subscribers.push(sender);
    }

    /// Signal again when the current window closes with requests still queued.
    pub fn notify_pending(&mut self) {
        if !self.paths.is_empty() {
            self.subscribers.retain(|sender| {
                !matches!(
                    sender.try_send(()),
                    Err(async_channel::TrySendError::Closed(_))
                )
            });
        }
    }

    /// Admission is atomic: a rejected batch never drops previously queued paths.
    pub fn enqueue(&mut self, paths: Vec<PathBuf>) -> Result<(), &'static str> {
        if paths.is_empty() || paths.len() > MAX_OPEN_PROJECTS {
            return Err("Expected 1–128 project paths");
        }
        let mut bytes = 0usize;
        for path in &paths {
            let size = path.as_os_str().as_encoded_bytes().len();
            if !path.is_absolute()
                || size > MAX_OPEN_PATH_BYTES
                || path.as_os_str().as_encoded_bytes().contains(&0)
            {
                return Err("Expected an absolute project path within the path limit");
            }
            bytes = bytes
                .checked_add(size)
                .ok_or("Project request is too large")?;
        }
        if self.paths.len() + paths.len() > MAX_OPEN_PROJECTS
            || self.bytes + bytes > MAX_OPEN_REQUEST_BYTES
        {
            return Err("Project open queue is full; retry after pending projects open");
        }
        self.bytes += bytes;
        self.paths.extend(paths);
        self.notify_pending();
        Ok(())
    }
    pub fn pop(&mut self) -> Option<PathBuf> {
        let path = self.paths.pop_front()?;
        self.bytes -= path.as_os_str().as_encoded_bytes().len();
        Some(path)
    }
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reopening_windows_releases_idle_queue_subscriptions() {
        let mut queue = ProjectOpenQueue::default();
        let (host, host_wake) = async_channel::bounded(1);
        queue.notify_on_enqueue(host);
        for _ in 0..3 {
            let (window, wake) = async_channel::bounded(1);
            queue.notify_on_enqueue(window);
            assert_eq!(queue.subscribers.len(), 2);
            drop(wake);
        }
        queue
            .enqueue(vec![std::env::temp_dir().join("project.zipzi")])
            .unwrap();
        assert!(host_wake.try_recv().is_ok());
        assert_eq!(queue.subscribers.len(), 1);
    }
}
