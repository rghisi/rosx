use crate::clock::CLOCK;
use crate::interrupt_controller::PlicController;
use crate::trap::TIMER_IRQ;
use kernel::kernel::request_resched;
use kernel::platform::interrupt;

const MS_PER_TICK: u64 = 10;

pub fn init(timebase_hz: u64) {
    CLOCK.init(timebase_hz as usize);
    interrupt::install::<PlicController>();
    let _ = interrupt::register_handler(TIMER_IRQ, timer_handler);
}

fn timer_handler(_irq: u32) {
    CLOCK.add_system_time_ms(MS_PER_TICK);
    request_resched();
}
