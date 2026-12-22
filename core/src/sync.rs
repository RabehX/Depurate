//! Locking that survives a crash in another task.

use std::sync::{Mutex, MutexGuard, PoisonError};

/// Locks `mutex` even if a task crashed while holding it. One failed request must not turn a feature
/// off for good, and none of the values kept behind these locks can be left half changed.
pub fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
