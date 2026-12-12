use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use tokio::sync::Notify;

pub const CLIENT_QUEUE_CAPACITY: usize = 25;

pub struct ClientAudioQueue {
    queue: Mutex<VecDeque<Bytes>>,
    notify: Notify,
    closed: Mutex<bool>,
    pub dropped_tx_frames: AtomicU64,
}

impl ClientAudioQueue {
    fn new() -> Self {
        Self {
            queue: Mutex::new(VecDeque::with_capacity(CLIENT_QUEUE_CAPACITY)),
            notify: Notify::new(),
            closed: Mutex::new(false),
            dropped_tx_frames: AtomicU64::new(0),
        }
    }

    /// Pushes an encoded frame with drop-oldest eviction when the client lags.
    pub fn push_drop_oldest(&self, frame: Bytes) {
        {
            let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
            if q.len() >= CLIENT_QUEUE_CAPACITY {
                q.pop_front();
                self.dropped_tx_frames.fetch_add(1, Ordering::Relaxed);
            }
            q.push_back(frame);
        }
        self.notify.notify_one();
    }

    pub fn close(&self) {
        {
            let mut closed = self.closed.lock().unwrap_or_else(|e| e.into_inner());
            *closed = true;
        }
        self.notify.notify_waiters();
    }

    pub async fn pop(&self) -> Option<Bytes> {
        loop {
            {
                let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(item) = q.pop_front() {
                    return Some(item);
                }
            }
            {
                let closed = self.closed.lock().unwrap_or_else(|e| e.into_inner());
                if *closed {
                    return None;
                }
            }
            self.notify.notified().await;
        }
    }
}

#[derive(Clone, Default)]
pub struct AudioFanout {
    clients: Arc<Mutex<HashMap<u32, Arc<ClientAudioQueue>>>>,
}

impl AudioFanout {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_client(&self, device_id: u32) -> Arc<ClientAudioQueue> {
        let q = Arc::new(ClientAudioQueue::new());
        let mut guard = self.clients.lock().unwrap_or_else(|e| e.into_inner());
        guard.insert(device_id, Arc::clone(&q));
        q
    }

    pub fn unregister_client(&self, device_id: u32) {
        let removed = {
            let mut guard = self.clients.lock().unwrap_or_else(|e| e.into_inner());
            guard.remove(&device_id)
        };
        if let Some(q) = removed {
            q.close();
        }
    }

    pub fn broadcast(&self, packet: &Bytes) {
        let targets: Vec<Arc<ClientAudioQueue>> = {
            let guard = self.clients.lock().unwrap_or_else(|e| e.into_inner());
            guard.values().cloned().collect()
        };
        for q in targets {
            q.push_drop_oldest(packet.clone());
        }
    }

    pub fn dropped_count(&self, device_id: u32) -> u64 {
        let guard = self.clients.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .get(&device_id)
            .map(|q| q.dropped_tx_frames.load(Ordering::Relaxed))
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn slow_client_drops_oldest_frames_without_blocking_fast_client() {
        let fanout = AudioFanout::new();
        let fast = fanout.register_client(1);
        let slow = fanout.register_client(2);

        for seq in 0..35u8 {
            fanout.broadcast(&Bytes::from(vec![seq]));
        }

        // Slow client capped at 25: oldest 10 frames (0..10) were evicted, keeping 10..35
        assert_eq!(slow.dropped_tx_frames.load(Ordering::Relaxed), 10);
        let first_slow = slow.pop().await.expect("slow frame");
        assert_eq!(first_slow[0], 10);

        let first_fast = fast.pop().await.expect("fast frame");
        assert_eq!(first_fast[0], 10);
    }
}
