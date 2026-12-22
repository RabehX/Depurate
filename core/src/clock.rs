//! The time, in the forms the daemon needs.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub fn epoch() -> Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default()
}

pub fn epoch_ms() -> u64 {
    epoch().as_millis() as u64
}

/// Milliseconds since boot, sleep included. Android's media sessions count time this way.
#[allow(clippy::unnecessary_cast)] // These fields have 32 bits on armv7.
pub fn since_boot_ms() -> i64 {
    let mut now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: `now` is a valid place to write the time to.
    unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut now) };
    now.tv_sec as i64 * 1000 + now.tv_nsec as i64 / 1_000_000
}

/// Today's date where the user is.
pub fn local_date() -> String {
    let now = local_time();
    format!("{:04}-{:02}-{:02}", now.tm_year + 1900, now.tm_mon + 1, now.tm_mday)
}

/// Minutes since midnight where the user is.
pub fn local_minutes() -> u16 {
    let now = local_time();
    (now.tm_hour * 60 + now.tm_min) as u16
}

fn local_time() -> libc::tm {
    // SAFETY: all zeroes is a valid `tm`, and both pointers are valid for the whole call.
    unsafe {
        let mut local: libc::tm = std::mem::zeroed();
        libc::localtime_r(&libc::time(std::ptr::null_mut()), &mut local);
        local
    }
}
