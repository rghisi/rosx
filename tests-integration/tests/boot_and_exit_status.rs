use std::time::Duration;

use runner_core::Capability;
use system::boot_disk::{APP_DIRECTORIES, Directory};
use tests_integration::qemu::QemuSession;
use tests_integration::shared::{self, SharedSession};

const BOOT_TIMEOUT: Duration = Duration::from_secs(90);
const EXIT_TIMEOUT: Duration = Duration::from_secs(15);
const SHELL_TIMEOUT: Duration = Duration::from_secs(10);
const SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(30);
const REPORT_LINES: [&str; 6] = [
    "KSTATSD memory snapshot",
    "used:",
    "free:",
    "total:",
    "largest free block:",
    "free blocks:",
];

fn requires_unpacked_root(case: &str) -> bool {
    if shared::unpacked_root() {
        return true;
    }
    eprintln!(
        "skip {case}: it needs an app set unpacked onto the root, and this platform's root carries none"
    );
    false
}

fn requires_ne2k_service_line(case: &str) -> bool {
    if tests_integration::arch::current().supports(Capability::Ne2k) {
        return true;
    }
    eprintln!(
        "skip {case}: the riscv64 boot plan has no NE2K service step"
    );
    false
}

fn requires_full_app_set(case: &str) -> bool {
    if shared::disk_root() {
        return true;
    }
    eprintln!(
        "skip {case}: it sweeps every app of the directory table, and this platform's root carries no device-chain apps"
    );
    false
}

#[test]
fn boot_shell_and_exit_status_share_one_session() {
    let mut group = SharedSession::spawn("boot_and_exit_status");

    group.case("kernel_boots", kernel_boots);
    group.case("shell_banner_and_prompt", shell_banner_and_prompt);
    group.case("mem_snapshot_reports_its_lines", mem_snapshot_reports_its_lines);
    group.case("nic_less_boot_reports_the_exited_network_service", nic_less_boot_reports_the_exited_network_service);
    group.case("shell_echoes_keystrokes", shell_echoes_keystrokes);
    group.case("shell_ls_and_unknown_command", shell_ls_and_unknown_command);
    group.case("exiting_from_main_is_silently_clean", exiting_from_main_is_silently_clean);
    group.case("explicit_exit_reports_its_code_to_the_shell", explicit_exit_reports_its_code_to_the_shell);
    group.case("a_waiting_parent_always_receives_the_clean_seven", a_waiting_parent_always_receives_the_clean_seven);
    group.case("user_panic_reports_an_abnormal_exit_to_the_shell", user_panic_reports_an_abnormal_exit_to_the_shell);
    group.case("malformed_exit_request_reports_usage_and_the_shell_survives", malformed_exit_request_reports_usage_and_the_shell_survives);
    group.case("every_app_answers_help_and_a_daemon_help_starts_no_second_daemon", every_app_answers_help);
}

fn kernel_boots(session: &mut QemuSession) {
    session.expect_output("[KERNEL] Initializing", BOOT_TIMEOUT);
    session.expect_output("[KERNEL] Starting", BOOT_TIMEOUT);
    if shared::disk_root() {
        session.expect_disk_boot();
    } else {
        session.expect_output("mount ok device=ram dir=/", BOOT_TIMEOUT);
    }
}

fn mem_snapshot_reports_its_lines(session: &mut QemuSession) {
    if !requires_unpacked_root("mem_snapshot_reports_its_lines") {
        return;
    }
    let mark = session.mark();
    session.send_line("mem");
    for needle in REPORT_LINES {
        session.expect_output_since(mark, needle, SNAPSHOT_TIMEOUT);
    }
    let after_report = session.mark();
    session.expect_output_since(after_report, "rose>", SNAPSHOT_TIMEOUT);
}

fn shell_banner_and_prompt(session: &mut QemuSession) {
    session.expect_output("ROSE Shell", Duration::from_secs(60));
    session.expect_output("rose>", Duration::from_secs(60));
}

fn nic_less_boot_reports_the_exited_network_service(session: &mut QemuSession) {
    if !requires_ne2k_service_line("nic_less_boot_reports_the_exited_network_service") {
        return;
    }
    session.expect_output("[INIT] NE2K service exited before ready", Duration::from_secs(60));
    session.expect_output("rose>", Duration::from_secs(60));
}

fn shell_echoes_keystrokes(session: &mut QemuSession) {
    let mark = session.mark();
    session.send_text("hello");
    session.expect_output_since(mark, "hello", SHELL_TIMEOUT);
}

fn shell_ls_and_unknown_command(session: &mut QemuSession) {
    let after_prompt = session.mark();
    session.send_line("ls");
    if shared::unpacked_root() {
        session.expect_output_since(after_prompt, "clear", SHELL_TIMEOUT);
        session.expect_output_since(after_prompt, "games", SHELL_TIMEOUT);
    }
    session.expect_output_since(after_prompt, "rose>", SHELL_TIMEOUT);
    let after_ls = session.mark();
    session.send_line("foo");
    session.expect_output_since(after_ls, "Unknown command: foo", SHELL_TIMEOUT);
}

fn exiting_from_main_is_silently_clean(session: &mut QemuSession) {
    if !requires_unpacked_root("exiting_from_main_is_silently_clean") {
        return;
    }
    let after_bare = session.mark();
    session.send_line("exiter");
    session.expect_output_since(after_bare, "rose>", EXIT_TIMEOUT);
    let report = session.content_since(after_bare);
    assert!(
        !report.contains("exited") && !report.contains("panicked"),
        "a clean zero exit must not produce a report, got:\n{report}"
    );
}

fn explicit_exit_reports_its_code_to_the_shell(session: &mut QemuSession) {
    if !requires_unpacked_root("explicit_exit_reports_its_code_to_the_shell") {
        return;
    }
    let after_zero = session.mark();
    session.send_line("exiter 0");
    session.expect_output_since(after_zero, "rose>", EXIT_TIMEOUT);
    assert!(
        !session.content_since(after_zero).contains("exited"),
        "exit 0 is a clean zero and must not produce a report"
    );

    let after_seven = session.mark();
    session.send_line("exiter 7");
    session.expect_output_since(after_seven, "exiter exited with code 7", EXIT_TIMEOUT);
    session.expect_output_since(after_seven, "rose>", EXIT_TIMEOUT);
}

fn a_waiting_parent_always_receives_the_clean_seven(session: &mut QemuSession) {
    if !requires_unpacked_root("a_waiting_parent_always_receives_the_clean_seven") {
        return;
    }
    for round in 1..=10 {
        let after = session.mark();
        session.send_line("exiter 7");
        session.expect_output_since(after, "exiter exited with code 7", EXIT_TIMEOUT);
        session.expect_output_since(after, "rose>", EXIT_TIMEOUT);
        let report = session.content_since(after);
        assert_eq!(
            report.matches("exited with").count(),
            1,
            "round {round}: the waiting parent must receive Clean(7) exactly once, got:\n{report}"
        );
    }
}

fn user_panic_reports_an_abnormal_exit_to_the_shell(session: &mut QemuSession) {
    if !requires_unpacked_root("user_panic_reports_an_abnormal_exit_to_the_shell") {
        return;
    }
    let after_panic = session.mark();
    session.send_line("exiter panic");
    session.expect_output_since(after_panic, "exiter panicked", EXIT_TIMEOUT);
    session.expect_output_since(after_panic, "rose>", EXIT_TIMEOUT);
}

fn malformed_exit_request_reports_usage_and_the_shell_survives(session: &mut QemuSession) {
    if !requires_unpacked_root("malformed_exit_request_reports_usage_and_the_shell_survives") {
        return;
    }
    let after_usage = session.mark();
    session.send_line("exiter not-a-code");
    session.expect_output_since(after_usage, "usage: exiter [code|panic]", EXIT_TIMEOUT);
    session.expect_output_since(after_usage, "exiter exited with code 2", EXIT_TIMEOUT);
    session.expect_output_since(after_usage, "rose>", EXIT_TIMEOUT);
}

fn run_ps_snapshot(session: &mut QemuSession) -> String {
    let mark = session.mark();
    session.send_line("ps");
    session.expect_output_since(mark, "processes,", SNAPSHOT_TIMEOUT);
    session.expect_output_since(mark, "rose>", SHELL_TIMEOUT);
    session.content_since(mark)
}

fn daemon_pids(report: &str) -> Vec<(String, String)> {
    let mut pids = Vec::new();
    for line in report.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let is_daemon = APP_DIRECTORIES
            .iter()
            .any(|(name, directory)| *directory == Directory::Srv && fields.len() == 5 && fields[4] == *name);
        if is_daemon {
            pids.push((fields[4].to_string(), fields[0].to_string()));
        }
    }
    pids
}

fn every_app_answers_help(session: &mut QemuSession) {
    if !requires_full_app_set("every_app_answers_help_and_a_daemon_help_starts_no_second_daemon") {
        return;
    }
    let before = daemon_pids(&run_ps_snapshot(session));
    for (name, directory) in APP_DIRECTORIES {
        let invocation = if directory == Directory::Srv {
            format!("/srv/{name} help")
        } else {
            format!("{name} help")
        };
        let mark = session.mark();
        session.send_line(&invocation);
        session.expect_output_since(mark, &format!("usage: {name}"), SHELL_TIMEOUT);
        session.expect_output_since(mark, &format!("{name} - "), SHELL_TIMEOUT);
        session.expect_output_since(mark, "rose>", SHELL_TIMEOUT);
    }
    let after = daemon_pids(&run_ps_snapshot(session));
    assert_eq!(
        before, after,
        "the help sweep must not start, stop or replace any process:\nbefore: {before:?}\nafter: {after:?}"
    );
}
