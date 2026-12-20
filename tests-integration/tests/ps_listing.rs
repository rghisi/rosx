use std::time::Duration;
use tests_integration::qemu::QemuSession;
use tests_integration::shared::{self, SharedSession};

const TABLE_TIMEOUT: Duration = Duration::from_secs(30);

#[test]
fn ps_listing_cases_share_one_session() {
    let mut group = SharedSession::spawn("ps_listing");
    group.case("ps_reports_a_process_table_over_ipc", ps_reports_a_process_table_over_ipc);
    group.case("ps_lists_live_processes_by_their_program_names", ps_lists_live_processes_by_their_program_names);
    group.case("ps_reports_vfsd_memory_against_its_mounted_root", ps_reports_vfsd_memory_against_its_mounted_root);
    group.case("ps_accounts_each_process_stack_to_its_own_group", ps_accounts_each_process_stack_to_its_own_group);
}

fn run_ps(session: &mut QemuSession) -> String {
    let mark = session.mark();
    session.send_line("ps");
    session.expect_output_since(mark, "processes,", TABLE_TIMEOUT);
    session.content_since(mark)
}

fn process_row(report: &str, name: &str) -> Option<(u32, u64)> {
    for line in report.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() == 5 && fields[4] == name {
            let pid = fields[0].parse::<u32>().ok()?;
            let mem_kib = fields[3].parse::<u64>().ok()?;
            return Some((pid, mem_kib));
        }
    }
    None
}

fn ps_reports_a_process_table_over_ipc(session: &mut QemuSession) {
    let report = run_ps(session);
    assert!(report.contains("PID") && report.contains("NAME"), "header missing: {report}");

    let after_report = session.mark();
    session.expect_output_since(after_report, "rose>", TABLE_TIMEOUT);
}

fn ps_lists_live_processes_by_their_program_names(session: &mut QemuSession) {
    let report = run_ps(session);
    assert!(process_row(&report, "ps").is_some(), "ps must list itself: {report}");
    assert!(process_row(&report, "shell").is_some(), "ps must list the shell: {report}");
}

fn ps_reports_vfsd_memory_against_its_mounted_root(session: &mut QemuSession) {
    let report = run_ps(session);
    let (_, vfsd_mem_kib) = process_row(&report, "vfsd").expect("ps must list vfsd");
    let (cap_kib, claim) = if shared::unpacked_root() {
        (
            4096,
            "vfsd's ramfs root hosts the whole unpacked app set (measured 3046 KiB), so the cap bounds growth, not thinness",
        )
    } else {
        (1024, "vfsd holds no block storage, so it must stay under a MiB")
    };
    assert!(
        vfsd_mem_kib < cap_kib,
        "{claim}, got {vfsd_mem_kib} KiB\n{report}"
    );
}

fn ps_accounts_each_process_stack_to_its_own_group(session: &mut QemuSession) {
    let report = run_ps(session);
    let (ps_pid, ps_mem_kib) = process_row(&report, "ps").expect("ps lists itself");
    let (_, shell_mem_kib) = process_row(&report, "shell").expect("ps must list the shell");

    assert!(ps_pid > 0, "ps carries a real pid");
    assert!(
        ps_mem_kib >= 48,
        "a process must account at least its own stack, got {ps_mem_kib} KiB\n{report}"
    );
    assert!(
        shell_mem_kib >= 48,
        "the shell must account at least its own stack, got {shell_mem_kib} KiB\n{report}"
    );
}
