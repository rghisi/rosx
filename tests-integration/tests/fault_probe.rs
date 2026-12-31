use std::time::Duration;

use tests_integration::arch;
use tests_integration::qemu::QemuSession;

const BOOT_BUDGET: Duration = Duration::from_secs(120);
const OP_BUDGET: Duration = Duration::from_secs(60);

#[test]
fn null_returns_cleanly_on_the_unprotected_twin() {
    assert_returns_cleanly("null");
}

#[test]
fn text_returns_cleanly_on_the_unprotected_twin() {
    assert_returns_cleanly("text");
}

fn assert_returns_cleanly(case: &str) {
    if arch::current().facts().name != "x86_64-mmu" {
        eprintln!("skip {case}: only x86_64-mmu is characterized at M0");
        return;
    }
    let mut session = QemuSession::spawn();
    session.expect_output("rose>", BOOT_BUDGET);
    let mark = session.mark();
    session.send_line(&format!("faultprb {case}"));
    session.expect_output_since(mark, &format!("faultprb {case}: write returned"), OP_BUDGET);
    session.expect_output_since(mark, "rose>", OP_BUDGET);
    let report = session.content_since(mark);
    assert!(
        !report.contains("[FAULT]")
            && !report.contains("faulted")
            && !report.contains("faultprb exited")
            && !report.contains("faultprb panicked"),
        "the unprotected {case} probe must return and exit cleanly, got:\n{report}"
    );
}
