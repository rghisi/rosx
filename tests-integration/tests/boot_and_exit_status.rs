use std::time::Duration;

use runner_core::Capability;
use system::boot_disk::{directory_of, APP_DIRECTORIES, Directory, RISCV64_APPS};
use tests_integration::qemu::QemuSession;
use tests_integration::shared::{self, SharedSession};

const BOOT_TIMEOUT: Duration = Duration::from_secs(90);
const EXIT_TIMEOUT: Duration = Duration::from_secs(15);
const SHELL_TIMEOUT: Duration = Duration::from_secs(10);
const SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(30);
const THREADS_TIMEOUT: Duration = Duration::from_secs(30);
const PIPED_THREADS_MIN_PIPE_LINES: usize = 12;
const REPORT_LINES: [&str; 6] = [
    "KSTATSD memory snapshot",
    "used:",
    "free:",
    "total:",
    "largest free block:",
    "free blocks:",
];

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
    if shared::disk_root() || tests_integration::arch::current().facts().name == "riscv64" {
        return true;
    }
    eprintln!(
        "skip {case}: it sweeps the platform's app roster (the directory table on a disk root, RISCV64_APPS on riscv64), and this platform has neither root shape"
    );
    false
}

fn help_sweep_roster() -> Vec<(&'static str, Directory)> {
    if shared::disk_root() {
        APP_DIRECTORIES.to_vec()
    } else {
        RISCV64_APPS
            .iter()
            .map(|name| {
                let directory = directory_of(name)
                    .unwrap_or_else(|| panic!("the roster app {name} has no directory table entry"));
                (*name, directory)
            })
            .collect()
    }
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
    group.case("returning_threads_terminate_and_wake_their_parent", returning_threads_terminate_and_wake_their_parent);
    group.case("piped_threads_do_not_close_the_pipe_for_the_rest_of_the_program", piped_threads_do_not_close_the_pipe_for_the_rest_of_the_program);
    group.case("every_app_answers_help_and_a_daemon_help_starts_no_second_daemon", every_app_answers_help);
    group.case("init_help_documents_the_plan_grammar", init_help_documents_the_plan_grammar);
}

fn kernel_boots(session: &mut QemuSession) {
    session.expect_output("[KERNEL] Initializing", BOOT_TIMEOUT);
    session.expect_output("[KERNEL] Starting", BOOT_TIMEOUT);
    if shared::disk_root() {
        session.expect_disk_boot();
        boot_service_probes_answer(session);
    } else {
        session.expect_output("mount ok device=ram dir=/", BOOT_TIMEOUT);
    }
}

fn boot_service_probes_answer(session: &mut QemuSession) {
    for probe in [
        "[INIT] ata ready",
        "[INIT] block ready",
        "[INIT] vfs ready",
        "[INIT] input ready",
        "[INIT] input/ps2keyboard0 ready",
        "[INIT] pci ready",
    ] {
        session.expect_output(probe, BOOT_TIMEOUT);
    }
}

fn mem_snapshot_reports_its_lines(session: &mut QemuSession) {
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
    session.expect_output("[INIT] ethernet service exited before ready", Duration::from_secs(60));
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
    session.expect_output_since(after_prompt, "clear", SHELL_TIMEOUT);
    session.expect_output_since(after_prompt, "games", SHELL_TIMEOUT);
    session.expect_output_since(after_prompt, "rose>", SHELL_TIMEOUT);
    let after_ls = session.mark();
    session.send_line("foo");
    session.expect_output_since(after_ls, "Unknown command: foo", SHELL_TIMEOUT);
}

fn exiting_from_main_is_silently_clean(session: &mut QemuSession) {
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
    let after_panic = session.mark();
    session.send_line("exiter panic");
    session.expect_output_since(after_panic, "exiter panicked", EXIT_TIMEOUT);
    session.expect_output_since(after_panic, "rose>", EXIT_TIMEOUT);
}

fn malformed_exit_request_reports_usage_and_the_shell_survives(session: &mut QemuSession) {
    let after_usage = session.mark();
    session.send_line("exiter not-a-code");
    session.expect_output_since(after_usage, "usage: exiter [code|panic]", EXIT_TIMEOUT);
    session.expect_output_since(after_usage, "exiter exited with code 2", EXIT_TIMEOUT);
    session.expect_output_since(after_usage, "rose>", EXIT_TIMEOUT);
}

fn returning_threads_terminate_and_wake_their_parent(session: &mut QemuSession) {
    let after = session.mark();
    session.send_line("threads");
    session.expect_output_since(after, "S1 FINAL=2000", THREADS_TIMEOUT);
    session.expect_output_since(after, "S5 WORKER_EXIT=Clean(0)", THREADS_TIMEOUT);
    session.expect_output_since(after, "rose>", THREADS_TIMEOUT);
    let report = session.content_since(after);
    assert!(
        !report.contains("exited") && !report.contains("panicked"),
        "a clean threads run must not produce an exit report, got:\n{report}"
    );
}

fn piped_threads_do_not_close_the_pipe_for_the_rest_of_the_program(session: &mut QemuSession) {
    let after = session.mark();
    session.send_line("threads | wc");
    session.expect_output_since(after, "rose>", THREADS_TIMEOUT);
    let report = session.content_since(after);
    let Some((lines, words, bytes)) = wc_counts_line(&report) else {
        panic!(
            "the pipeline must answer one 'lines words bytes' line, got:\n{report}"
        );
    };
    assert!(
        lines >= PIPED_THREADS_MIN_PIPE_LINES,
        "the whole program must cross the pipe: a thread exiting through \
         Syscall::exit would detach the process stdio on its way out, and \
         every later print would bypass wc; wc counted {lines} lines \
         ({words} words, {bytes} bytes), want at least \
         {PIPED_THREADS_MIN_PIPE_LINES}, transcript:\n{report}"
    );
}

fn wc_counts_line(report: &str) -> Option<(usize, usize, usize)> {
    for line in report.lines().rev() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() == 3 && fields.iter().all(|field| !field.is_empty() && field.chars().all(|c| c.is_ascii_digit())) {
            let counted = (fields[0].parse().ok()?, fields[1].parse().ok()?, fields[2].parse().ok()?);
            return Some(counted);
        }
    }
    None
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

const INIT_PLAN_PRIMITIVES: [(&str, &str); 6] = [
    ("service", "service rom:vfsd VFS"),
    ("run", "run rom:mount ram /"),
    ("handoff", "handoff rom:shell"),
    ("conf", "conf rom:unpack.recipe"),
    ("mkdir", "mkdir /bin"),
    ("copy", "copy rom:shell /bin/shell"),
];

fn init_help_documents_the_plan_grammar(session: &mut QemuSession) {
    let mark = session.mark();
    session.send_line("init help");
    session.expect_output_since(mark, "usage: init <config>", SHELL_TIMEOUT);
    for (verb, example) in INIT_PLAN_PRIMITIVES {
        session.expect_output_since(mark, &format!("  {verb} - "), SHELL_TIMEOUT);
        session.expect_output_since(mark, &format!("  {example}"), SHELL_TIMEOUT);
    }
    session.expect_output_since(mark, "rose>", SHELL_TIMEOUT);
}

fn every_app_answers_help(session: &mut QemuSession) {
    if !requires_full_app_set("every_app_answers_help_and_a_daemon_help_starts_no_second_daemon") {
        return;
    }
    let before = daemon_pids(&run_ps_snapshot(session));
    for (name, directory) in help_sweep_roster() {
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
