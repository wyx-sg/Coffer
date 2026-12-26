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

    /// Spawn a supervised task that is cancelled when shutdown is signalled.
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
        if let Ok(mut set) = self.tasks.lock() {
            while set.try_join_next().is_some() {}
            set.spawn(wrapped);
        }
    }

    /// Signal shutdown and await every supervised task (aborting stragglers).
    pub async fn shutdown_all(&self) {
        let _ = self.shutdown_tx.send(true);
        let mut set = match self.tasks.lock() {
            Ok(mut guard) => std::mem::replace(&mut *guard, JoinSet::new()),
            Err(_) => JoinSet::new(),
        };
        set.abort_all();
        while set.join_next().await.is_some() {}
    }
}

impl Default for TaskSupervisor {
    fn default() -> Self {
        Self::new()
    }
}
