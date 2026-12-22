//! What the daemon writes to its log.

use std::fmt::Arguments;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::LazyLock;

use crate::clock::epoch_ms;

/// Writes a line only in debug mode. Otherwise the message is not even put together.
macro_rules! debug {
    ($($arg:tt)*) => {
        if $crate::log::debug_enabled() {
            $crate::log::write_debug(format_args!($($arg)*));
        }
    };
}

/// Writes about problems that can repeat many times a second, but at most one every two seconds.
macro_rules! warn_rarely {
    ($($arg:tt)*) => { $crate::log::write_rarely(format_args!($($arg)*)) };
}

pub fn debug_enabled() -> bool {
    static ENABLED: LazyLock<bool> = LazyLock::new(|| std::env::var("DEPURATE_DEBUG").is_ok_and(|value| value == "1"));
    *ENABLED
}

pub fn write_debug(message: Arguments) {
    let ms = epoch_ms() % 86_400_000;
    let (hours, minutes, seconds) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60);
    eprintln!("[{hours:02}:{minutes:02}:{seconds:02}.{:03}][depurate-dbg] {message}", ms % 1000);
}

pub fn write_rarely(message: Arguments) {
    static LAST_MS: AtomicU64 = AtomicU64::new(0);
    if debug_enabled() {
        return write_debug(message);
    }
    let (now, last) = (epoch_ms(), LAST_MS.load(Relaxed));
    if now.saturating_sub(last) >= 2000 && LAST_MS.compare_exchange(last, now, Relaxed, Relaxed).is_ok() {
        eprintln!("[depurate] {message}");
    }
}
