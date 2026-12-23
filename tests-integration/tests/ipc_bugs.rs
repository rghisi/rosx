use std::time::Duration;
use tests_integration::qemu::QemuSession;
use tests_integration::shared::start_ipd;

const READY_TIMEOUT: Duration = Duration::from_secs(60);
const SHELL_TIMEOUT: Duration = Duration::from_secs(15);
const A3_TIMEOUT: Duration = Duration::from_secs(120);
const BOOT_BUDGET: Duration = Duration::from_secs(240);
const A2_TIMEOUT: Duration = Duration::from_secs(120);

#[test]
fn ipcprobe_answers_help() {
    let mut session = QemuSession::spawn();
    session.expect_output("rose>", READY_TIMEOUT);
    let mark = session.mark();
    session.send_line("ipcprobe help");
    session.expect_output_since(mark, "usage: ipcprobe", SHELL_TIMEOUT);
    session.expect_output_since(mark, "ipcprobe - ", SHELL_TIMEOUT);
    session.expect_output_since(mark, "rose>", SHELL_TIMEOUT);
}

#[test]
fn a3_five_idle_connections_keep_their_read_replies_freed() {
    let mut session = QemuSession::spawn();
    session.expect_output("rose>", READY_TIMEOUT);
    let mark = session.mark();
    session.send_line("ipcprobe a3");
    session.expect_output_since(mark, "IPCPROBE A3 done", A3_TIMEOUT);
    let report = session.content_since(mark);
    assert!(
        report.contains("IPCPROBE A3 done 5/5"),
        "every idle connection must keep its 64 KiB reply freed, got:\n{report}"
    );
    session.expect_output_since(mark, "rose>", SHELL_TIMEOUT);
}

#[test]
fn a2_the_payload_outlives_the_read_by_ipd() {
    if !tests_integration::arch::requires_ne2k("a2_the_payload_outlives_the_read_by_ipd") {
        return;
    }
    let mut session = QemuSession::spawn_ne2k_pci();
    session.expect_output("rose>", BOOT_BUDGET);
    start_ipd(&mut session);
    let mark = session.mark();
    session.send_line("ipcprobe a2");
    session.expect_output_since(mark, "IPCPROBE A2 done", A2_TIMEOUT);
    let report = session.content_since(mark);
    eprintln!("A2 REPORT START\n{report}\nA2 REPORT END");
    assert!(
        !report.contains("[IPD] send payload unread"),
        "ipd found the send payload already released, got:\n{report}"
    );
    assert!(
        report.contains("[IPD] send to"),
        "the unconfigured ipd must refuse the send after it drained the payload, got:\n{report}"
    );
    session.expect_output_since(mark, "rose>", SHELL_TIMEOUT);
}
