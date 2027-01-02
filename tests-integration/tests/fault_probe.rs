use std::process::Command;
use std::time::Duration;

use tests_integration::arch;
use tests_integration::kernel_build::kernel_elf;
use tests_integration::qemu::QemuSession;

const BOOT_BUDGET: Duration = Duration::from_secs(120);
const OP_BUDGET: Duration = Duration::from_secs(60);
const PAGE_BYTES: u64 = 4096;
const HIGHER_HALF_WINDOW: u64 = 0xFFFF_8000_0000_0000;

#[test]
fn null_reports_and_ends_program_in_its_own_vm() {
    let _ = assert_ends_program("null", "0x2", "0x0", "faultprb");
}

#[test]
fn text_reports_and_ends_program_in_its_own_vm() {
    let _ = assert_ends_program("text", "0x3", "0xffff800000100000", "faultprb");
}

#[test]
fn rodata_reports_and_ends_program_in_its_own_vm() {
    if arch::current().facts().name != "x86_64-mmu" {
        eprintln!("skip rodata: only x86_64-mmu has protected kernel sections");
        return;
    }
    let rodata_start = kernel_symbol("rodata_start");
    let text_end = kernel_symbol("text_end");
    assert!(
        rodata_start >= text_end,
        "rodata_start={rodata_start:#x} is not beyond text_end={text_end:#x}"
    );
    let address = format!("{rodata_start:#x}");
    let _ = assert_ends_program(
        &format!("rodata {address}"),
        "0x3",
        &address,
        "faultprb",
    );
}

#[test]
fn high_reports_and_ends_program_in_its_own_vm() {
    let _ = assert_ends_program("high", "0x2", "0x100000000", "faultprb");
}

#[test]
fn cli_returns_cleanly_on_the_unprotected_twin() {
    if arch::current().facts().name != "x86_64-mmu" {
        eprintln!("skip cli: the unprotected twin is the characterization port");
        return;
    }
    let mut session = QemuSession::spawn();
    session.expect_output("rose>", BOOT_BUDGET);
    let mark = session.mark();
    session.send_line("faultprb cli");
    session.expect_output_since(mark, "faultprb cli: returned", OP_BUDGET);
    session.expect_output_since(mark, "rose>", OP_BUDGET);
    std::thread::sleep(Duration::from_millis(500));
    let report = session.content_since(mark);
    assert!(!report.contains("[FAULT]"), "the cli probe faulted:\n{report}");
    assert!(!report.contains("faultprb faulted"), "the cli probe ended abnormally:\n{report}");
    assert!(!report.contains("panicked"), "the cli probe panicked:\n{report}");
    assert!(!report.contains("[IRQGUARD]"), "the cli probe tripped the IRQ guard:\n{report}");
    assert!(session.is_running(), "the VM exited after the cli probe:\n{report}");
}

#[test]
fn overflow_reports_and_ends_program_in_its_own_vm() {
    let _ = assert_overflow_guard("overflow");
}

#[test]
fn overflow_after_thread_reports_and_ends_program_in_its_own_vm() {
    let Some(report) = assert_overflow_guard("overflow-after-thread") else {
        return;
    };
    assert!(
        report.contains("faultprb overflow-after-thread: worker exited"),
        "the worker did not exit before the overflow:\n{report}"
    );
}

fn assert_overflow_guard(case: &str) -> Option<String> {
    if arch::current().facts().name != "x86_64-mmu" {
        eprintln!("skip {case}: only x86_64-mmu has stack guards");
        return None;
    }
    let mut session = QemuSession::spawn();
    let boot_mark = session.mark();
    session.expect_output("rose>", BOOT_BUDGET);
    let mark = session.mark();
    session.send_line(&format!("faultprb {case}"));
    session.expect_output_since(mark, "[FAULT] vector=14 error=0x2 addr=", OP_BUDGET);
    session.expect_output_since(mark, "[FAULT] app fault, ending program", OP_BUDGET);
    session.expect_output_since(mark, "faultprb faulted", OP_BUDGET);
    session.expect_output_since(mark, "rose>", OP_BUDGET);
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
    let fault_at = full_report
        .find("[FAULT] vector=14")
        .expect("the overflow fault line is present");
    let fault_line = full_report
        .lines()
        .find(|line| line.contains("[FAULT] vector=14"))
        .expect("the overflow fault line is present");
    let guard_line = full_report[..fault_at]
        .lines()
        .rev()
        .find(|line| line.contains("[MMU] guard unmap="))
        .expect("the fault-time diagnostic identifies the task stack guard");
    assert!(
        !full_report[..function_at].contains("[MMU] guard unmap="),
        "normal stack allocation logged a guard diagnostic:\n{full_report}"
    );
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
        report.contains("faultprb faulted"),
        "missing faulted shell report:\n{report}"
    );
    assert!(
        report.contains("rose>"),
        "the shell did not answer after the fault:\n{report}"
    );
    assert!(
        !report.contains("faultprb overflow: recursion returned"),
        "the recursion returned:\n{report}"
    );
    assert!(
        !report.contains("[IRQGUARD]"),
        "the fault path tripped the IRQ guard:\n{report}"
    );
    assert!(
        session.is_running(),
        "the VM exited after the fault:\n{report}"
    );
    Some(report)
}

#[test]
fn thread_reports_and_ends_the_whole_program() {
    if arch::current().facts().name != "x86_64-mmu" {
        eprintln!("skip thread: only x86_64-mmu has fault handlers");
        return;
    }
    let report = assert_ends_program("thread", "0x2", "0x0", "EPT");
    assert!(
        report.contains("faultprb thread: spawning worker"),
        "the worker was not spawned:\n{report}"
    );
    assert!(
        !report.contains("faultprb thread: worker write returned"),
        "the worker write returned:\n{report}"
    );
    assert!(
        !report.contains("faultprb thread: main returned"),
        "the main thread outlived the fault:\n{report}"
    );
}

#[test]
fn syscall_reports_a_kernel_fault_and_halts() {
    if arch::current().facts().name != "x86_64-mmu" {
        eprintln!("skip syscall: only x86_64-mmu has fault handlers");
        return;
    }
    let mut session = QemuSession::spawn();
    session.expect_output("rose>", BOOT_BUDGET);
    let mark = session.mark();
    session.send_line("faultprb syscall");
    session.expect_output_since(
        mark,
        "[FAULT] vector=14 error=0x3 addr=0xffff800000100000",
        OP_BUDGET,
    );
    session.expect_output_since(mark, "[FAULT] kernel fault, halting", OP_BUDGET);
    std::thread::sleep(Duration::from_millis(500));
    let report = session.content_since(mark);
    let fault_line = report
        .lines()
        .find(|line| line.contains("[FAULT] vector=14"))
        .expect("the kernel fault line is present");
    let rip = hex_field(fault_line, "rip=");
    assert!(rip >= HIGHER_HALF_WINDOW, "the faulting RIP is not kernel code:\n{report}");
    assert!(report.contains("task=kernel"), "missing kernel task name:\n{report}");
    assert!(
        !report.contains("faultprb syscall: output write returned"),
        "the output write returned:\n{report}"
    );
    assert!(!report.contains("faultprb faulted"), "the program was ended instead of halting:\n{report}");
    assert!(!report.contains("rose>"), "the shell still answers after the kernel fault:\n{report}");
    assert!(
        !report.contains("[IRQGUARD]"),
        "the kernel fault path tripped the IRQ guard:\n{report}"
    );
    assert!(session.is_running(), "the VM exited after the kernel fault:\n{report}");
}

#[test]
fn syscall_restores_kernel_text_on_flat_x86_ports() {
    let name = arch::current().facts().name;
    if name == "x86_64-mmu" {
        eprintln!("skip flat syscall restoration: the twin requires a kernel halt");
        return;
    }
    if name != "x86_64" && name != "x86_32" {
        eprintln!("skip flat syscall restoration: faultprb is not in this roster");
        return;
    }
    let mut session = QemuSession::spawn();
    session.expect_output("rose>", BOOT_BUDGET);
    let mark = session.mark();
    session.send_line("faultprb syscall");
    session.expect_output_since(
        mark,
        "faultprb syscall: output write returned; original restored",
        OP_BUDGET,
    );
    session.expect_output_since(mark, "rose>", OP_BUDGET);
    std::thread::sleep(Duration::from_millis(500));
    let report = session.content_since(mark);
    assert!(!report.contains("[FAULT]"), "the flat probe faulted:\n{report}");
    assert!(
        !report.contains("faultprb syscall: restore mismatch"),
        "the restored bytes differ from the original:\n{report}"
    );
    assert!(session.is_running(), "the flat VM exited:\n{report}");
}

fn assert_ends_program(case: &str, error: &str, address: &str, task: &str) -> String {
    if arch::current().facts().name != "x86_64-mmu" {
        eprintln!("skip {case}: only x86_64-mmu has fault handlers");
        return String::new();
    }
    let mut session = QemuSession::spawn();
    session.expect_output("rose>", BOOT_BUDGET);
    let mark = session.mark();
    session.send_line(&format!("faultprb {case}"));
    let fault = format!("[FAULT] vector=14 error={error} addr={address}");
    session.expect_output_since(mark, &fault, OP_BUDGET);
    session.expect_output_since(mark, "[FAULT] app fault, ending program", OP_BUDGET);
    session.expect_output_since(mark, "faultprb faulted", OP_BUDGET);
    session.expect_output_since(mark, "rose>", OP_BUDGET);
    std::thread::sleep(Duration::from_millis(500));
    let report = session.content_since(mark);
    assert!(
        report.contains(&format!("task={task}")),
        "missing task name {task}:\n{report}"
    );
    assert!(
        !report.contains("write returned"),
        "the write returned:\n{report}"
    );
    assert!(
        report.contains("faultprb faulted"),
        "missing faulted shell report:\n{report}"
    );
    assert!(
        report.contains("rose>"),
        "the shell did not answer after the fault:\n{report}"
    );
    assert!(
        !report.contains("[IRQGUARD]"),
        "the fault path tripped the IRQ guard:\n{report}"
    );
    assert!(session.is_running(), "the VM exited after the fault:\n{report}");
    report
}

fn kernel_symbol(name: &str) -> u64 {
    let output = Command::new("nm")
        .arg("-n")
        .arg(kernel_elf())
        .output()
        .unwrap_or_else(|error| panic!("failed to execute nm for {name}: {error}"));
    assert!(
        output.status.success(),
        "nm failed for {name}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("nm output is UTF-8");
    let line = stdout
        .lines()
        .find(|line| {
            let mut fields = line.split_whitespace();
            let Some(address) = fields.next() else {
                return false;
            };
            u64::from_str_radix(address, 16).is_ok() && fields.any(|field| field == name)
        })
        .unwrap_or_else(|| panic!("nm did not report {name}"));
    let address = line.split_whitespace().next().unwrap();
    u64::from_str_radix(address, 16).expect("nm address is hexadecimal")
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
