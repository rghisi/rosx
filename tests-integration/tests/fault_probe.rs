use std::time::Duration;

use tests_integration::arch;
use tests_integration::qemu::QemuSession;

const BOOT_BUDGET: Duration = Duration::from_secs(120);
const OP_BUDGET: Duration = Duration::from_secs(60);

#[test]
fn null_reports_and_halts_in_its_own_vm() {
    assert_reports_and_halts("null", "0x2", "0x0");
}

#[test]
fn text_reports_and_halts_in_its_own_vm() {
    assert_reports_and_halts("text", "0x3", "0xffff800000100000");
}

#[test]
fn rodata_reports_and_halts_in_its_own_vm() {
    assert_reports_and_halts("rodata", "0x3", "0xffff800000143000");
}

#[test]
fn high_reports_and_halts_in_its_own_vm() {
    assert_reports_and_halts("high", "0x2", "0x100000000");
}

#[test]
fn overflow_reports_and_halts_in_its_own_vm() {
    if arch::current().facts().name != "x86_64-mmu" {
        eprintln!("skip overflow: only x86_64-mmu has stack guards");
        return;
    }
    let mut session = QemuSession::spawn();
    session.expect_output("rose>", BOOT_BUDGET);
    let mark = session.mark();
    session.send_line("faultprb overflow");
    session.expect_output_since(mark, "[FAULT] vector=14 error=0x2 addr=", OP_BUDGET);
    session.expect_output_since(mark, "[FAULT] app fault, halting", OP_BUDGET);
    std::thread::sleep(Duration::from_millis(500));
    let report = session.content_since(mark);
    assert!(
        report.contains("task=faultprb"),
        "missing task name:\n{report}"
    );
    assert!(
        !report.contains("faultprb overflow: recursion returned"),
        "the recursion returned:\n{report}"
    );
    assert!(
        !report.contains("rose>"),
        "the shell still answers after the fault:\n{report}"
    );
    assert!(
        session.is_running(),
        "the VM exited after the fault:\n{report}"
    );
}

fn assert_reports_and_halts(case: &str, error: &str, address: &str) {
    if arch::current().facts().name != "x86_64-mmu" {
        eprintln!("skip {case}: only x86_64-mmu has fault handlers");
        return;
    }
    let mut session = QemuSession::spawn();
    session.expect_output("rose>", BOOT_BUDGET);
    let mark = session.mark();
    session.send_line(&format!("faultprb {case}"));
    let fault = format!("[FAULT] vector=14 error={error} addr={address}");
    session.expect_output_since(mark, &fault, OP_BUDGET);
    session.expect_output_since(mark, "[FAULT] app fault, halting", OP_BUDGET);
    std::thread::sleep(Duration::from_millis(500));
    let report = session.content_since(mark);
    assert!(report.contains("task=faultprb"), "missing task name:\n{report}");
    assert!(
        !report.contains(&format!("faultprb {case}: write returned")),
        "the write returned:\n{report}"
    );
    assert!(!report.contains("rose>"), "the shell still answers after the fault:\n{report}");
    assert!(session.is_running(), "the VM exited after the fault:\n{report}");
}
