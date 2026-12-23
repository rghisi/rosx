use std::time::Duration;
use tests_integration::qemu::QemuSession;

const READY_TIMEOUT: Duration = Duration::from_secs(60);
const SHELL_TIMEOUT: Duration = Duration::from_secs(15);
const A3_TIMEOUT: Duration = Duration::from_secs(120);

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
