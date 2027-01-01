use std::collections::BTreeSet;
use std::time::Duration;
use tests_integration::arch::requires_roster_app;
use tests_integration::qemu::QemuSession;
use tests_integration::shared::{process_names, process_set_drift, SharedSession};

const CASE_TIMEOUT: Duration = Duration::from_secs(90);
const INTERRUPT_TIMEOUT: Duration = Duration::from_secs(30);

#[test]
fn sync_probe_cases_share_one_session() {
    let mut group = SharedSession::spawn("sync_probe");
    group.case("philosophers", philosophers);
    group.case("smokers", smokers);
    group.case("buffer", buffer);
    group.case("hang_then_ctrl_c_removes_the_whole_program", hang_then_ctrl_c);
}

fn run_case(session: &mut QemuSession, case: &str) {
    let mark = session.mark();
    session.send_line(&format!("syncprb {case}"));
    let pass = format!("SYNCPROBE {case} PASS");
    session.expect_output_since(mark, &pass, CASE_TIMEOUT);
    session.expect_output_since(mark, "rose>", CASE_TIMEOUT);
    let output = session.content_since(mark);
    let fail = format!("SYNCPROBE {case} FAIL");
    assert!(!output.contains(&fail), "the {case} case failed:\n{output}");
}

fn philosophers(session: &mut QemuSession) {
    if !requires_roster_app("syncprb", "sync_probe.philosophers") {
        return;
    }
    run_case(session, "philosophers");
}

fn smokers(session: &mut QemuSession) {
    if !requires_roster_app("syncprb", "sync_probe.smokers") {
        return;
    }
    run_case(session, "smokers");
}

fn buffer(session: &mut QemuSession) {
    if !requires_roster_app("syncprb", "sync_probe.buffer") {
        return;
    }
    run_case(session, "buffer");
}

fn process_set(session: &mut QemuSession) -> BTreeSet<String> {
    let mark = session.mark();
    let report = session.run_command("ps", |delta| delta.contains("processes,"), 1, CASE_TIMEOUT);
    session.expect_output_since(mark, "rose>", CASE_TIMEOUT);
    process_names(&report)
}

fn hang_then_ctrl_c(session: &mut QemuSession) {
    if !requires_roster_app("syncprb", "sync_probe.hang") {
        return;
    }
    let baseline = process_set(session);
    let mark = session.mark();
    session.send_line("syncprb hang");
    session.expect_output_since(mark, "SYNCPROBE hang PASS", CASE_TIMEOUT);
    session.send_key('\x03');
    session.expect_output_since(mark, "^C", INTERRUPT_TIMEOUT);
    session.expect_output_since(mark, "rose>", INTERRUPT_TIMEOUT);

    let ps_mark = session.mark();
    session.send_line("ps");
    session.expect_output_since(ps_mark, "processes,", CASE_TIMEOUT);
    session.expect_output_since(ps_mark, "rose>", CASE_TIMEOUT);
    let report = session.content_since(ps_mark);
    let current = process_names(&report);
    if let Some(drift) = process_set_drift(&baseline, &current) {
        panic!("Ctrl-C changed the process set:\n{drift}\n{report}");
    }
}
