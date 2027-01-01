use std::time::Duration;

use tests_integration::arch;
use tests_integration::qemu::QemuSession;

const BOOT_BUDGET: Duration = Duration::from_secs(120);
const OP_BUDGET: Duration = Duration::from_secs(60);
const PAGE_BYTES: u64 = 4096;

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
    let boot_mark = session.mark();
    session.expect_output("rose>", BOOT_BUDGET);
    let mark = session.mark();
    session.send_line("faultprb overflow");
    session.expect_output_since(mark, "[FAULT] vector=14 error=0x2 addr=", OP_BUDGET);
    session.expect_output_since(mark, "[FAULT] app fault, halting", OP_BUDGET);
    std::thread::sleep(Duration::from_millis(500));
    let report = session.content_since(mark);
    let full_report = session.content_since(boot_mark);
    let function_at = full_report
        .find("faultprb overflow: function=")
        .expect("the probe prints its recursive function address");
    let function_line = full_report
        .lines()
        .find(|line| line.contains("faultprb overflow: function="))
        .expect("the function marker has a line");
    let guard_line = full_report[..function_at]
        .lines()
        .rev()
        .find(|line| line.contains("[MMU] guard unmap="))
        .expect("the kernel logged the task stack guard");
    let fault_line = full_report
        .lines()
        .find(|line| line.contains("[FAULT] vector=14"))
        .expect("the overflow fault line is present");
    let fault_address = hex_field(fault_line, "addr=");
    let expected_guard = hex_field(guard_line, "guard unmap=");
    let function_address = hex_field(function_line, "function=");
    let rip = hex_field(fault_line, "rip=");
    let fault_page = fault_address & !(PAGE_BYTES - 1);
    assert_eq!(
        fault_page, expected_guard,
        "the fault did not hit the kernel-logged stack guard: guard={expected_guard:#x}, fault={fault_address:#x}\n{full_report}"
    );
    assert_eq!(expected_guard & (PAGE_BYTES - 1), 0);
    let function_end = function_address
        .checked_add(PAGE_BYTES)
        .expect("the recursive function address does not overflow");
    assert!(
        rip >= function_address && rip < function_end,
        "the faulting RIP is outside overflow_frame: function={function_address:#x}, rip={rip:#x}\n{full_report}"
    );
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

fn hex_field(line: &str, field: &str) -> u64 {
    let value = line
        .split(field)
        .nth(1)
        .unwrap_or_else(|| panic!("the line lacks {field:?}: {line}"))
        .split_whitespace()
        .next()
        .expect("the field has a value")
        .trim_end_matches(',');
    let value = value.strip_prefix("0x").unwrap_or(value);
    u64::from_str_radix(value, 16).unwrap_or_else(|error| panic!("bad {field:?} value {value:?}: {error}"))
}
