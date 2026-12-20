use std::time::Duration;
use tests_integration::arch;
use tests_integration::qemu::QemuSession;

const BOOT_BUDGET: Duration = Duration::from_secs(120);
const OP_BUDGET: Duration = Duration::from_secs(60);
const POOL_EMPTY_REFUSAL: &str =
    "mmio probe: acquire refused: MMIO range not in the platform pool";
const RANGE_HELD_REFUSAL: &str = "mmio probe: acquire refused: MMIO range already acquired";

#[test]
fn mmio_acquire_answers_with_the_platforms_true_refusal() {
    let refused = match arch::current().facts().name {
        "riscv64" => RANGE_HELD_REFUSAL,
        _ => POOL_EMPTY_REFUSAL,
    };
    let mut session = QemuSession::spawn();
    session.expect_output("rose>", BOOT_BUDGET);
    let mark = session.mark();
    session.send_line("mmio");
    session.expect_output_since(mark, refused, OP_BUDGET);
}
