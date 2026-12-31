use std::time::Duration;
use tests_integration::qemu::QemuSession;

const BOOT_BUDGET: Duration = Duration::from_secs(120);
const LAUNCH_BUDGET: Duration = Duration::from_secs(60);
const WORKLOAD_BUDGET: Duration = Duration::from_secs(300);

fn run(session: &mut QemuSession, command: &str, needle: &str) -> String {
    let mark = session.mark();
    session.send_line(command);
    session.expect_output_since(mark, needle, WORKLOAD_BUDGET);
    session.expect_output_since(mark, "rose>", WORKLOAD_BUDGET);
    session.content_since(mark)
}

#[test]
fn the_returned_apps_launch_from_the_disc() {
    if tests_integration::arch::current().facts().name != "psx" {
        return;
    }
    let mut session = QemuSession::spawn();
    session.expect_output("rose>", BOOT_BUDGET);

    let mark = session.mark();
    session.send_line("snake");
    session.expect_output_since(mark, "+", LAUNCH_BUDGET);
    session.send_line_unacked("q");
    session.expect_output_since(mark, "Goodbye!", LAUNCH_BUDGET);
    session.expect_output_since(mark, "rose>", LAUNCH_BUDGET);

    let mark = session.mark();
    session.send_line("tetris");
    session.expect_output_since(mark, "TETRIS", LAUNCH_BUDGET);
    session.send_line_unacked("Q");
    session.expect_output_since(mark, "Goodbye!", LAUNCH_BUDGET);
    session.expect_output_since(mark, "rose>", LAUNCH_BUDGET);

    let mark = session.mark();
    session.send_line("conway");
    session.expect_output_since(mark, "CONWAY", LAUNCH_BUDGET);
    session.send_line_unacked("Q");
    session.expect_output_since(mark, "rose>", LAUNCH_BUDGET);

    run(&mut session, "stress align", "=== Main Thread Finished ===");
    run(&mut session, "bench yield", "bench.done suite=yield");
    run(&mut session, "fsbench /tmp/fsbrun 1", "bench.done suite=fsbench");
}
