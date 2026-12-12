use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::sync::{Mutex, mpsc};

use super::client::{AcpClient, AcpEvent};

/// Maximum number of idle, already-initialized `agy acp --stdio` processes kept warm.
const MAX_POOLED: usize = 2;

/// Pool of warm `agy acp --stdio` processes.
///
/// Cold-starting `agy acp --stdio` pays process spawn + JSON-RPC `initialize` (~200 ms) plus
/// the first language-server attach (~1 s). Keeping a pre-warmed standby process and recycling
/// idle `AcpClient`s on tab close / session switch drops subsequent `session/new` and
/// `session/load` calls to ~20 ms.
pub struct AcpPool {
    agy_bin: String,
    warm_cwd: String,
    clients: Mutex<Vec<AcpClient>>,
    warming: AtomicBool,
    shutting_down: AtomicBool,
}

impl AcpPool {
    pub fn new(agy_bin: String) -> Self {
        let warm_cwd = std::env::current_dir()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|_| ".".to_string());
        Self {
            agy_bin,
            warm_cwd,
            clients: Mutex::new(Vec::new()),
            warming: AtomicBool::new(false),
            shutting_down: AtomicBool::new(false),
        }
    }

    /// Takes the warmest available client (LIFO: recycled language-server-warmed clients first)
    /// and attaches `events_tx`. Returns `(client, Some((name, version)))` if `initialize` has
    /// already completed, or `(client, None)` if `initialize` is still in flight.
    pub async fn take(
        &self,
        events_tx: mpsc::UnboundedSender<AcpEvent>,
    ) -> Option<(AcpClient, Option<(String, String)>)> {
        let mut guard = self.clients.lock().await;
        while let Some(client) = guard.pop() {
            if !client.is_alive() {
                continue;
            }
            let init = client.attach(events_tx);
            return Some((client, init));
        }
        None
    }

    /// Returns an idle, healthy `AcpClient` to the pool so the next new/resumed Agy session
    /// skips cold start. Unhealthy or busy clients are shut down quietly instead.
    pub async fn recycle(&self, client: AcpClient) {
        if self.shutting_down.load(Ordering::Acquire)
            // Kimi shares the client type; only `agy` processes may be reused.
            || client.backend() != crate::orbit::backend::BackendKind::Agy
            || !client.is_alive()
            || !client.is_initialized()
            || client.has_pending().await
        {
            client.shutdown_quietly().await;
            return;
        }
        client.detach();
        let evicted = {
            let mut guard = self.clients.lock().await;
            if self.shutting_down.load(Ordering::Acquire) {
                Some(client)
            } else {
                guard.retain(AcpClient::is_alive);
                guard.push(client);
                if guard.len() > MAX_POOLED {
                    Some(guard.remove(0))
                } else {
                    None
                }
            }
        };
        if let Some(old) = evicted {
            old.shutdown_quietly().await;
        }
    }

    /// Spawns one standby `agy acp --stdio` process in the background if the pool is empty.
    pub fn prewarm(self: &Arc<Self>) {
        if self.shutting_down.load(Ordering::Acquire) {
            return;
        }
        if self
            .warming
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let pool = Arc::clone(self);
        tokio::spawn(async move {
            let need = {
                let mut guard = pool.clients.lock().await;
                guard.retain(AcpClient::is_alive);
                guard.is_empty() && !pool.shutting_down.load(Ordering::Acquire)
            };
            if need && let Ok(client) = AcpClient::spawn_standby(&pool.agy_bin, &pool.warm_cwd) {
                if client.initialize().await.is_ok() {
                    let mut guard = pool.clients.lock().await;
                    if pool.shutting_down.load(Ordering::Acquire) || guard.len() >= MAX_POOLED {
                        drop(guard);
                        client.shutdown_quietly().await;
                    } else {
                        // Insert at the bottom so already language-server-warmed recycled clients
                        // stay on top of the LIFO stack.
                        guard.insert(0, client);
                    }
                } else {
                    client.shutdown_quietly().await;
                }
            }
            pool.warming.store(false, Ordering::Release);
        });
    }

    /// Shuts down every pooled process cleanly on app exit.
    pub async fn shutdown_all(&self) {
        self.shutting_down.store(true, Ordering::Release);
        let clients: Vec<AcpClient> = {
            let mut guard = self.clients.lock().await;
            std::mem::take(&mut *guard)
        };
        for client in clients {
            client.shutdown_quietly().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn empty_pool_returns_none_and_shutdown_blocks_prewarm() {
        let pool = Arc::new(AcpPool::new("nonexistent-agy-binary".to_string()));
        let (tx, _rx) = mpsc::unbounded_channel();
        assert!(pool.take(tx.clone()).await.is_none());

        pool.shutdown_all().await;
        pool.prewarm();
        assert!(pool.take(tx).await.is_none());
    }
}
