use std::time::Duration;
use tests_integration::arch;
use tests_integration::qemu::QemuSession;

const BOOT_BUDGET: Duration = Duration::from_secs(120);
const OP_BUDGET: Duration = Duration::from_secs(60);
const POOL_EMPTY_REFUSAL: &str =
    "mmio probe: acquire refused: I/O range not in the platform pool";
const RANGE_HELD_REFUSAL: &str = "mmio probe: acquire refused: I/O range already acquired";

#[test]
fn io_acquire_answers_with_the_platforms_true_refusal() {
    let refused = match arch::current().facts().name {
        "riscv64" | "riscv32" => RANGE_HELD_REFUSAL,
        _ => POOL_EMPTY_REFUSAL,
    };
    let mut session = QemuSession::spawn();
    session.expect_output("rose>", BOOT_BUDGET);
    let mark = session.mark();
    session.send_line("mmio");
    session.expect_output_since(mark, refused, OP_BUDGET);
}

#[test]
fn the_pooled_range_held_by_a_driver_answers_busy_on_x86() {
    let expected = match arch::current().facts().name {
        "riscv64" | "riscv32" | "psx" => POOL_EMPTY_REFUSAL,
        _ => RANGE_HELD_REFUSAL,
    };
    let mut session = QemuSession::spawn();
    session.expect_output("rose>", BOOT_BUDGET);
    let mark = session.mark();
    session.send_line("mmio 0x1f0 0x8");
    session.expect_output_since(mark, expected, OP_BUDGET);
}

#[test]
fn an_unheld_pooled_range_acquires_on_x86() {
    let expected = match arch::current().facts().name {
        "riscv64" | "riscv32" | "psx" => POOL_EMPTY_REFUSAL,
        _ => "mmio probe: window at 0x280 len 0x8",
    };
    let mut session = QemuSession::spawn();
    session.expect_output("rose>", BOOT_BUDGET);
    let mark = session.mark();
    session.send_line("mmio 0x280 0x8");
    session.expect_output_since(mark, expected, OP_BUDGET);
}
