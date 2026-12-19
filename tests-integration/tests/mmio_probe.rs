use std::time::Duration;
use tests_integration::qemu::QemuSession;

const BOOT_BUDGET: Duration = Duration::from_secs(120);
const OP_BUDGET: Duration = Duration::from_secs(60);
const REFUSED_MARKER: &str = "mmio probe: acquire refused: MMIO range not in the platform pool";

#[test]
fn mmio_acquire_answers_not_in_pool_when_the_platform_pool_is_empty() {
    let mut session = QemuSession::spawn();
    session.expect_output("rose>", BOOT_BUDGET);
    let mark = session.mark();
    session.send_line("mmio");
    session.expect_output_since(mark, REFUSED_MARKER, OP_BUDGET);
}
