use std::time::Duration;
use tests_integration::qemu::QemuSession;

const READY_TIMEOUT: Duration = Duration::from_secs(60);
const SHELL_TIMEOUT: Duration = Duration::from_secs(15);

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
