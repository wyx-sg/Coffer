//! Global supervised task boundary shared by channels, proxy and ops.

use std::future::Future;
use std::sync::Mutex;

use tokio::sync::watch;
use tokio::task::JoinSet;

/// Owns every background task a subsystem spawns so graceful shutdown drains
/// them instead of leaking detached tasks.
pub struct TaskSupervisor {
    shutdown_tx: watch::Sender<bool>,
    tasks: Mutex<JoinSet<()>>,
}

impl TaskSupervisor {
    #[must_use]
    pub fn new() -> Self {
        let (shutdown_tx, _) = watch::channel(false);
        Self {
            shutdown_tx,
            tasks: Mutex::new(JoinSet::new()),
        }
    }

    #[must_use]
    pub fn shutdown_signal(&self) -> watch::Receiver<bool> {
        self.shutdown_tx.subscribe()
    }

    /// Spawn a supervised task that is cancelled immediately when shutdown is signalled.
    pub fn spawn<F>(&self, future: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let mut signal = self.shutdown_tx.subscribe();
        let wrapped = async move {
            tokio::select! {
                () = future => {}
                _ = async move {
                    loop {
                        if *signal.borrow() {
                            break;
                        }
                        if signal.changed().await.is_err() {
                            break;
                        }
                    }
                } => {}
            }
        };
        self.register_task(wrapped);
    }

    /// Spawn a supervised task that observes `shutdown_rx` cooperatively so it can
    /// flush/drain within [`Self::shutdown_all`]'s grace window before abort.
    pub fn spawn_cooperative<F, Fut>(&self, make_future: F)
    where
        F: FnOnce(watch::Receiver<bool>) -> Fut,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let signal = self.shutdown_tx.subscribe();
        self.register_task(make_future(signal));
    }

    fn register_task<F>(&self, future: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        if let Ok(mut set) = self.tasks.lock() {
            while let Some(res) = set.try_join_next() {
                if let Err(err) = res
                    && err.is_panic()
                {
                    eprintln!("axrel supervisor: supervised task panicked: {err}");
                }
            }
            set.spawn(future);
        }
    }

    /// Signal shutdown, wait briefly for tasks to drain gracefully, log panics,
    /// and abort any stragglers.
    pub async fn shutdown_all(&self) {
        let _ = self.shutdown_tx.send(true);
        let mut set = match self.tasks.lock() {
            Ok(mut guard) => std::mem::replace(&mut *guard, JoinSet::new()),
            Err(_) => JoinSet::new(),
        };
        let grace = tokio::time::Duration::from_millis(1500);
        let drain = async {
            while let Some(res) = set.join_next().await {
                if let Err(err) = res
                    && err.is_panic()
                {
                    eprintln!("axrel supervisor: supervised task panicked during shutdown: {err}");
                }
            }
        };
        if tokio::time::timeout(grace, drain).await.is_err() {
            set.abort_all();
            while let Some(res) = set.join_next().await {
                if let Err(err) = res
                    && err.is_panic()
                {
                    eprintln!("axrel supervisor: supervised task panicked: {err}");
                }
            }
        }
    }
}

impl Default for TaskSupervisor {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[tokio::test]
    async fn spawn_cooperative_drains_cleanly_on_shutdown() {
        let sup = TaskSupervisor::new();
        let drained = Arc::new(AtomicBool::new(false));
        let drained_task = Arc::clone(&drained);
        sup.spawn_cooperative(move |mut rx| async move {
            let _ = rx.changed().await;
            tokio::time::sleep(tokio::time::Duration::from_millis(20)).await;
            drained_task.store(true, Ordering::SeqCst);
        });
        tokio::task::yield_now().await;
        sup.shutdown_all().await;
        assert!(drained.load(Ordering::SeqCst));
    }
}
