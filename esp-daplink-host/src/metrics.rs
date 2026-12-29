use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Instant;

pub static USB_SESSIONS: AtomicU64 = AtomicU64::new(0);
pub static EP0_REQUESTS: AtomicU64 = AtomicU64::new(0);
pub static EP1_OUT_FRAMES: AtomicU64 = AtomicU64::new(0);
pub static EP1_OUT_BYTES: AtomicU64 = AtomicU64::new(0);
pub static EP1_IN_FRAMES: AtomicU64 = AtomicU64::new(0);
pub static EP1_IN_BYTES: AtomicU64 = AtomicU64::new(0);
pub static LINK_REQUESTS: AtomicU64 = AtomicU64::new(0);
pub static LINK_RETRIES: AtomicU64 = AtomicU64::new(0);
pub static LINK_ERRORS: AtomicU64 = AtomicU64::new(0);

// Command round-trip latency in microseconds.
pub static LINK_RTT_US_LAST: AtomicU32 = AtomicU32::new(0);
pub static LINK_RTT_US_EWMA: AtomicU32 = AtomicU32::new(0);
pub static LINK_RTT_US_MAX: AtomicU32 = AtomicU32::new(0);

static START: OnceLock<Instant> = OnceLock::new();
static LAST_LINK_ERROR: Mutex<Option<String>> = Mutex::new(None);

pub fn mark_start() {
    let _ = START.set(Instant::now());
}

pub fn uptime_secs() -> u64 {
    START.get().map(|t| t.elapsed().as_secs()).unwrap_or(0)
}

pub fn bump(counter: &AtomicU64) {
    counter.fetch_add(1, Ordering::Relaxed);
}

pub fn add(counter: &AtomicU64, n: u64) {
    counter.fetch_add(n, Ordering::Relaxed);
}

pub fn note_link_error(msg: String) {
    bump(&LINK_ERRORS);
    if let Ok(mut slot) = LAST_LINK_ERROR.lock() {
        *slot = Some(msg);
    }
}

pub fn note_rtt(micros: u64) {
    let sample = micros.min(u32::MAX as u64) as u32;
    LINK_RTT_US_LAST.store(sample, Ordering::Relaxed);

    // EWMA with alpha = 0.2.
    let prev = LINK_RTT_US_EWMA.load(Ordering::Relaxed) as u64;
    let avg = if prev == 0 {
        sample as u64
    } else {
        (prev * 4 + sample as u64) / 5
    };
    LINK_RTT_US_EWMA.store(avg.min(u32::MAX as u64) as u32, Ordering::Relaxed);

    let mut cur = LINK_RTT_US_MAX.load(Ordering::Relaxed);
    while sample > cur {
        match LINK_RTT_US_MAX.compare_exchange_weak(
            cur,
            sample,
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(_) => break,
            Err(actual) => cur = actual,
        }
    }
}

pub fn last_link_error() -> Option<String> {
    LAST_LINK_ERROR.lock().ok().and_then(|s| s.clone())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use super::LINK_RTT_US_EWMA;
    use super::LINK_RTT_US_LAST;
    use super::LINK_RTT_US_MAX;
    use super::note_rtt;

    #[test]
    fn rtt_tracks_last_ewma_and_monotonic_max() {
        LINK_RTT_US_LAST.store(0, Ordering::Relaxed);
        LINK_RTT_US_EWMA.store(0, Ordering::Relaxed);
        LINK_RTT_US_MAX.store(0, Ordering::Relaxed);

        note_rtt(1000);
        assert_eq!(LINK_RTT_US_LAST.load(Ordering::Relaxed), 1000);
        assert_eq!(LINK_RTT_US_EWMA.load(Ordering::Relaxed), 1000);
        assert_eq!(LINK_RTT_US_MAX.load(Ordering::Relaxed), 1000);

        note_rtt(500);
        assert_eq!(LINK_RTT_US_LAST.load(Ordering::Relaxed), 500);
        assert_eq!(LINK_RTT_US_EWMA.load(Ordering::Relaxed), 900);
        assert_eq!(LINK_RTT_US_MAX.load(Ordering::Relaxed), 1000);
    }
}
