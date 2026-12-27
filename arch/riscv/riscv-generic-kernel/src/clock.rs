use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
use riscv_generic::tick;

pub const TICK_RATE_HZ: u64 = 100;

pub static CLOCK: Clock = Clock::new();

pub struct Clock {
    time_high: AtomicU32,
    time_low: AtomicU32,
    timebase_hz: AtomicUsize,
    deadline_high: AtomicU32,
    deadline_low: AtomicU32,
}

impl Clock {
    pub const fn new() -> Self {
        Clock {
            time_high: AtomicU32::new(0),
            time_low: AtomicU32::new(0),
            timebase_hz: AtomicUsize::new(0),
            deadline_high: AtomicU32::new(0),
            deadline_low: AtomicU32::new(0),
        }
    }

    pub fn init(&self, timebase_hz: usize) {
        self.timebase_hz.store(timebase_hz, Relaxed);
    }

    pub fn system_time_ms(&self) -> u64 {
        loop {
            let high = self.time_high.load(Relaxed);
            let low = self.time_low.load(Relaxed);
            let high_again = self.time_high.load(Relaxed);
            if high == high_again {
                return ((high as u64) << 32) | low as u64;
            }
        }
    }

    pub fn add_system_time_ms(&self, delta: u64) {
        let (high, low) = tick::wrapping_add(
            self.time_high.load(Relaxed),
            self.time_low.load(Relaxed),
            delta,
        );
        self.time_low.store(low, Relaxed);
        self.time_high.store(high, Relaxed);
    }

    pub fn tick_delta(&self) -> u64 {
        let timebase = self.timebase_hz.load(Relaxed) as u64;
        let delta = timebase / TICK_RATE_HZ;
        if delta == 0 {
            panic!("the FDT timebase {timebase} is too small for a {TICK_RATE_HZ} Hz tick");
        }
        delta
    }

    pub fn begin(&self, now: u64) -> u64 {
        let deadline = now.wrapping_add(self.tick_delta());
        self.store_deadline(deadline);
        deadline
    }

    pub fn rearm(&self, now: u64) -> u64 {
        let delta = self.tick_delta();
        let next = tick::wrapping_add(
            self.deadline_high.load(Relaxed),
            self.deadline_low.load(Relaxed),
            delta,
        );
        let (now_high, now_low) = ((now >> 32) as u32, now as u32);
        let deadline = if tick::le(next.0, next.1, now_high, now_low) {
            now.wrapping_add(delta)
        } else {
            ((next.0 as u64) << 32) | next.1 as u64
        };
        self.store_deadline(deadline);
        deadline
    }

    fn store_deadline(&self, value: u64) {
        self.deadline_low.store(value as u32, Relaxed);
        self.deadline_high.store((value >> 32) as u32, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adding_ms_carries_into_the_high_word() {
        let clock = Clock::new();
        clock.add_system_time_ms(u64::from(u32::MAX) - 9);
        assert_eq!(clock.system_time_ms(), u64::from(u32::MAX) - 9);
        clock.add_system_time_ms(10);
        assert_eq!(clock.system_time_ms(), 1 << 32);
    }

    #[test]
    fn a_deadline_behind_the_clock_resyncs_to_now_plus_one_tick() {
        let clock = Clock::new();
        clock.init(10_000);
        assert_eq!(clock.begin(1_000), 1_100);
        assert_eq!(clock.rearm(5_000), 5_100);
        assert_eq!(clock.rearm(5_100), 5_200);
    }

    #[test]
    #[should_panic(expected = "too small for a 100 Hz tick")]
    fn a_timebase_too_small_for_the_tick_panics() {
        let clock = Clock::new();
        clock.init(50);
        let _ = clock.tick_delta();
    }
}
