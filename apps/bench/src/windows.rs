use core::sync::atomic::{AtomicU8, Ordering};
use usrlib::println;
use usrlib::syscall::Syscall;

const MIN_WINDOW_MS: u64 = 800;
const TARGET_WINDOW_MS: u64 = 1200;
#[cfg(target_arch = "x86_64")]
const MIN_WINDOW_TSC_MS: u64 = 100;
#[cfg(target_arch = "x86_64")]
const TARGET_WINDOW_TSC_MS: u64 = 150;
const MAX_ITERATIONS: u64 = 64_000_000;
const MEASURE_REPS: usize = 3;
#[cfg(target_arch = "x86_64")]
const TICKS_PER_MS: u64 = 1_000_000;

static CLOCK_TSC: AtomicU8 = AtomicU8::new(0);

pub(crate) fn set_clock_tsc(enabled: bool) {
    CLOCK_TSC.store(u8::from(enabled), Ordering::Relaxed);
}

#[cfg(target_arch = "x86_64")]
pub(crate) fn tsc_supported() -> bool {
    true
}

#[cfg(not(target_arch = "x86_64"))]
pub(crate) fn tsc_supported() -> bool {
    false
}

pub(crate) fn run_phase(phase: &str, detail: &str, operation: &mut dyn FnMut() -> bool) {
    let Some(iterations) = calibrate(operation) else {
        println!("bench.{phase} {detail} result=oom stage=calibrate");
        return;
    };
    warm_up(operation, iterations);
    let mut best_ms: Option<u64> = None;
    for rep in 1..=MEASURE_REPS {
        let Some(elapsed_ms) = time_window(operation, iterations) else {
            println!("bench.{phase} {detail} result=oom rep={rep}");
            return;
        };
        best_ms = Some(best_ms.map_or(elapsed_ms, |best| best.min(elapsed_ms)));
        let ops_per_sec = ops_per_sec(iterations, elapsed_ms);
        let ns = ns_per_op(iterations, elapsed_ms);
        println!(
            "bench.{phase} {detail} rep={rep} iterations={iterations} elapsed_ms={elapsed_ms} ops_per_sec={ops_per_sec} ns_per_op={ns}"
        );
    }
    if let Some(elapsed_ms) = best_ms {
        let ops_per_sec = ops_per_sec(iterations, elapsed_ms);
        let ns = ns_per_op(iterations, elapsed_ms);
        println!(
            "bench.{phase}.best {detail} iterations={iterations} elapsed_ms={elapsed_ms} ops_per_sec={ops_per_sec} ns_per_op={ns} reps={MEASURE_REPS}"
        );
    }
}

fn calibrate(operation: &mut dyn FnMut() -> bool) -> Option<u64> {
    let (min_window_ms, target_window_ms) = window_bounds_ms();
    let mut iterations = 64u64;
    loop {
        let elapsed_ms = time_window(operation, iterations)?;
        if elapsed_ms >= min_window_ms || iterations >= MAX_ITERATIONS {
            return Some(iterations);
        }
        let projected = if elapsed_ms == 0 {
            iterations.saturating_mul(16)
        } else {
            iterations.saturating_mul(target_window_ms / elapsed_ms.max(1))
        };
        iterations = projected
            .max(iterations.saturating_mul(2))
            .min(MAX_ITERATIONS);
    }
}

fn window_bounds_ms() -> (u64, u64) {
    #[cfg(target_arch = "x86_64")]
    {
        if clock_is_tsc() {
            return (MIN_WINDOW_TSC_MS, TARGET_WINDOW_TSC_MS);
        }
    }
    (MIN_WINDOW_MS, TARGET_WINDOW_MS)
}

fn warm_up(operation: &mut dyn FnMut() -> bool, iterations: u64) {
    let warmup_iterations = (iterations / 4).max(1);
    let _ = time_window(operation, warmup_iterations);
}

fn time_window(operation: &mut dyn FnMut() -> bool, iterations: u64) -> Option<u64> {
    let start = now_ms();
    for _ in 0..iterations {
        if !operation() {
            return None;
        }
    }
    Some(now_ms() - start)
}

fn now_ms() -> u64 {
    #[cfg(target_arch = "x86_64")]
    {
        if clock_is_tsc() {
            return (cycle_counter() + TICKS_PER_MS / 2) / TICKS_PER_MS;
        }
    }
    Syscall::now()
}

#[cfg(target_arch = "x86_64")]
fn clock_is_tsc() -> bool {
    CLOCK_TSC.load(Ordering::Relaxed) != 0
}

/// Reads the x86 cycle counter for the bench sweep's TSC clock. Under QEMU
/// `-icount shift=0,sleep=off` the counter advances with the virtual clock at
/// one tick per counted instruction (one virtual nanosecond), so a delta is a
/// deterministic instruction count; ring-3 execution was verified in QEMU
/// 10.2.1. Outside that mode the counter is host time, and the harness only
/// selects this clock under icount. See docs/rationale/bench-tsc-cycle-counter.md.
#[cfg(target_arch = "x86_64")]
fn cycle_counter() -> u64 {
    unsafe { core::arch::x86_64::_rdtsc() }
}

fn ops_per_sec(iterations: u64, elapsed_ms: u64) -> u64 {
    iterations.saturating_mul(1000) / elapsed_ms.max(1)
}

fn ns_per_op(iterations: u64, elapsed_ms: u64) -> u64 {
    elapsed_ms.saturating_mul(1_000_000) / iterations.max(1)
}
