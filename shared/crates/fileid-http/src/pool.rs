use crate::conn::Conn;
use crate::url::Scheme;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    pub scheme: Scheme,
    pub host: String,
    pub port: u16,
    pub proxied: bool,
}

struct Idle {
    conn: Conn,
    since: Instant,
}

/// Idle keep-alive connections, newest first out. A limit of zero disables reuse.
pub(crate) struct Pool {
    idle: Mutex<HashMap<Key, Vec<Idle>>>,
    max_idle_per_host: usize,
    idle_timeout: Duration,
}

impl Pool {
    pub fn new(max_idle_per_host: usize, idle_timeout: Duration) -> Self {
        Self {
            idle: Mutex::new(HashMap::new()),
            max_idle_per_host,
            idle_timeout,
        }
    }

    pub fn enabled(&self) -> bool {
        self.max_idle_per_host > 0
    }

    pub fn take(&self, key: &Key) -> Option<Conn> {
        let mut idle = self.idle.lock().unwrap_or_else(|e| e.into_inner());
        let connections = idle.get_mut(key)?;
        let fresh_after = Instant::now().checked_sub(self.idle_timeout);
        while let Some(entry) = connections.pop() {
            if fresh_after.is_none_or(|limit| entry.since >= limit) {
                return Some(entry.conn);
            }
        }
        None
    }

    pub fn put(&self, key: Key, conn: Conn) {
        if !self.enabled() {
            return;
        }
        let mut idle = self.idle.lock().unwrap_or_else(|e| e.into_inner());
        let connections = idle.entry(key).or_default();
        if let Some(limit) = Instant::now().checked_sub(self.idle_timeout) {
            connections.retain(|entry| entry.since >= limit);
        }
        connections.push(Idle {
            conn,
            since: Instant::now(),
        });
        if connections.len() > self.max_idle_per_host {
            connections.remove(0);
        }
    }
}
