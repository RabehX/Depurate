//! A small cache for answers from other services.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::sync::lock;

pub struct Cache<V> {
    capacity: usize,
    ttl: Duration,
    entries: Mutex<HashMap<String, Entry<V>>>,
}

struct Entry<V> {
    value: V,
    expires: Instant,
    last_used: Instant,
}

impl<V: Clone> Cache<V> {
    pub fn new(capacity: usize, ttl: Duration) -> Self {
        Self { capacity, ttl, entries: Mutex::default() }
    }

    pub fn get(&self, key: &str) -> Option<V> {
        let now = Instant::now();
        let mut entries = lock(&self.entries);
        let entry = entries.get_mut(key).filter(|entry| entry.expires > now)?;
        entry.last_used = now;
        Some(entry.value.clone())
    }

    pub fn contains(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// Stores a value. When the cache is full, the value unused for longest makes room.
    pub fn insert(&self, key: &str, value: V) {
        let now = Instant::now();
        let mut entries = lock(&self.entries);
        if entries.len() >= self.capacity && !entries.contains_key(key) {
            let oldest = entries.iter().min_by_key(|(_, entry)| entry.last_used).map(|(key, _)| key.clone());
            if let Some(oldest) = oldest {
                entries.remove(&oldest);
            }
        }
        entries.insert(key.to_owned(), Entry { value, expires: now + self.ttl, last_used: now });
    }
}
