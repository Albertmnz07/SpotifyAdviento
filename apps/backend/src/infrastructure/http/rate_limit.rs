use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const MAX_TRACKED_CLIENTS: usize = 10_000;

/// Fixed-window request limiter keyed by client.
pub struct RequestRateLimiter {
    max_requests: usize,
    window: Duration,
    clients: Mutex<HashMap<String, (Instant, usize)>>,
}

impl RequestRateLimiter {
    pub fn new(max_requests: usize, window: Duration) -> Self {
        Self {
            max_requests,
            window,
            clients: Mutex::new(HashMap::new()),
        }
    }

    /// Counts a request against the client's window; returns `Some(retry_after_secs)` when over the limit.
    pub fn try_acquire(&self, client_key: &str) -> Option<u64> {
        let now = Instant::now();
        let mut clients = self.clients.lock().unwrap_or_else(|e| e.into_inner());

        if clients.len() >= MAX_TRACKED_CLIENTS && !clients.contains_key(client_key) {
            let window = self.window;
            clients.retain(|_, (start, _)| now.duration_since(*start) < window);
            if clients.len() >= MAX_TRACKED_CLIENTS {
                clients.clear();
            }
        }

        let entry = clients.entry(client_key.to_string()).or_insert((now, 0));
        if now.duration_since(entry.0) >= self.window {
            *entry = (now, 0);
        }
        if entry.1 >= self.max_requests {
            let remaining = self.window.saturating_sub(now.duration_since(entry.0));
            return Some(remaining.as_secs().max(1));
        }
        entry.1 += 1;
        None
    }
}
