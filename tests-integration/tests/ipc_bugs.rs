use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::Duration;
use tests_integration::qemu::QemuSession;
use tests_integration::shared::{start_ipd, start_tcpd};

const READY_TIMEOUT: Duration = Duration::from_secs(60);
const SHELL_TIMEOUT: Duration = Duration::from_secs(15);
const A3_TIMEOUT: Duration = Duration::from_secs(120);
const BOOT_BUDGET: Duration = Duration::from_secs(240);
const A2_TIMEOUT: Duration = Duration::from_secs(120);
const B1_TIMEOUT: Duration = Duration::from_secs(60);
const B1B_TIMEOUT: Duration = Duration::from_secs(120);
const B2_TIMEOUT: Duration = Duration::from_secs(60);
const B3_TIMEOUT: Duration = Duration::from_secs(60);
const CONFIG_BUDGET: Duration = Duration::from_secs(120);

fn early_server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind the early listener");
    let port = listener.local_addr().expect("read the early port").port();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                return;
            };
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(1));
                let _ = stream.write_all(b"early");
                let _ = stream.flush();
                let mut sink = [0u8; 64];
                loop {
                    match stream.read(&mut sink) {
                        Ok(0) | Err(_) => return,
                        Ok(_) => {}
                    }
                }
            });
        }
    });
    port
}

fn echo_line_server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind the echo listener");
    let port = listener.local_addr().expect("read the echo port").port();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                return;
            };
            thread::spawn(move || {
                let mut line = String::new();
                if BufReader::new(&stream).read_line(&mut line).is_err() {
                    return;
                }
                let line = line.trim_end_matches(['\n', '\r']);
                if stream.write_all(format!("echo: {line}\n").as_bytes()).is_err() {
                    return;
                }
                let _ = stream.flush();
                let mut sink = [0u8; 64];
                loop {
                    match stream.read(&mut sink) {
                        Ok(0) | Err(_) => return,
                        Ok(_) => {}
                    }
                }
            });
        }
    });
    port
}

fn bring_up_tcpd(session: &mut QemuSession) {
    session.expect_output("rose>", BOOT_BUDGET);
    start_ipd(session);
    session.run_command(
        "ip config 10.0.2.15/24 gw 10.0.2.2",
        |delta| delta.contains("ip configured 10.0.2.15/24 gw 10.0.2.2"),
        5,
        CONFIG_BUDGET,
    );
    start_tcpd(session);
}

#[test]
fn ipcprobe_answers_help() {
    if !tests_integration::arch::requires_roster_app("ipcprobe", "ipcprobe_answers_help") {
        return;
    }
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
    if !tests_integration::arch::requires_roster_app(
        "ipcprobe",
        "a3_five_idle_connections_keep_their_read_replies_freed",
    ) {
        return;
    }
    let mut session = QemuSession::spawn();
    session.expect_output("rose>", READY_TIMEOUT);
    let mark = session.mark();
    session.send_line("ipcprobe a3");
    session.expect_output_since(mark, "IPCPROBE A3 done 5/5", A3_TIMEOUT);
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

#[test]
fn b1_write_after_a_timed_out_read_returns() {
    if !tests_integration::arch::requires_ne2k("b1_write_after_a_timed_out_read_returns") {
        return;
    }
    let port = echo_line_server();
    let mut session = QemuSession::spawn_ne2k_pci();
    bring_up_tcpd(&mut session);
    let mark = session.mark();
    session.run_command(
        &format!("ipcprobe b1 10.0.2.2 {port}"),
        |delta| delta.contains("IPCPROBE B1 done"),
        2,
        B1_TIMEOUT,
    );
    let report = session.content_since(mark);
    eprintln!("B1 REPORT START\n{report}\nB1 REPORT END");
    assert!(
        report.contains("IPCPROBE B1 wrote"),
        "the write after a timed-out read never returned, got:\n{report}"
    );
    assert!(
        report.contains("IPCPROBE B1 data 9 echo: hi"),
        "the echo of the written line never arrived, got:\n{report}"
    );
    session.expect_output_since(mark, "rose>", SHELL_TIMEOUT);
}

#[test]
fn b1_two_writes_keep_the_first_echo_across_the_chunked_write() {
    if !tests_integration::arch::requires_ne2k("b1_two_writes_keep_the_first_echo_across_the_chunked_write") {
        return;
    }
    let port = echo_line_server();
    let mut session = QemuSession::spawn_ne2k_pci();
    bring_up_tcpd(&mut session);
    let mark = session.mark();
    session.run_command(
        &format!("ipcprobe b1-2w 10.0.2.2 {port}"),
        |delta| delta.contains("IPCPROBE B1-2W done"),
        2,
        B1_TIMEOUT,
    );
    let report = session.content_since(mark);
    eprintln!("B1-2W REPORT START\n{report}\nB1-2W REPORT END");
    assert!(
        report.contains("IPCPROBE B1-2W data 10 echo: one"),
        "the echo stored during the chunked write never reached the read, got:\n{report}"
    );
    session.expect_output_since(mark, "rose>", SHELL_TIMEOUT);
}

#[test]
fn b2_read_char_from_a_spawned_task_gets_its_key() {
    if !tests_integration::arch::requires_roster_app(
        "ipcprobe",
        "b2_read_char_from_a_spawned_task_gets_its_key",
    ) {
        return;
    }
    let mut session = QemuSession::spawn();
    session.expect_output("rose>", READY_TIMEOUT);
    let mark = session.mark();
    session.send_line("ipcprobe b2");
    session.expect_output_since(mark, "IPCPROBE B2 waiting", SHELL_TIMEOUT);
    session.send_key('x');
    session.expect_output_since(mark, "IPCPROBE B2 done", B2_TIMEOUT);
    let report = session.content_since(mark);
    eprintln!("B2 REPORT START\n{report}\nB2 REPORT END");
    assert!(
        report.contains("IPCPROBE B2 char 'x'"),
        "the spawned task never got the key typed for it, got:\n{report}"
    );
    session.expect_output_since(mark, "rose>", SHELL_TIMEOUT);
}

#[test]
fn b2_bench_completes_a_thousand_nowait_reads() {
    if !tests_integration::arch::requires_roster_app(
        "ipcprobe",
        "b2_bench_completes_a_thousand_nowait_reads",
    ) {
        return;
    }
    let mut session = QemuSession::spawn();
    session.expect_output("rose>", READY_TIMEOUT);
    let mark = session.mark();
    session.send_line("ipcprobe b2-bench");
    session.expect_output_since(mark, "IPCPROBE B2-BENCH 1000 calls", B2_TIMEOUT);
    let report = session.content_since(mark);
    let bench = report
        .lines()
        .find(|line| line.contains("IPCPROBE B2-BENCH"))
        .unwrap_or("no bench line");
    eprintln!("B2-BENCH {bench}");
    assert!(
        report.contains("IPCPROBE B2-BENCH 1000 calls"),
        "the bench never finished, got:\n{report}"
    );
    session.expect_output_since(mark, "rose>", SHELL_TIMEOUT);
}

#[test]
fn b3_a_spawned_task_prints_into_the_pipe() {
    if !tests_integration::arch::requires_roster_app(
        "ipcprobe",
        "b3_a_spawned_task_prints_into_the_pipe",
    ) {
        return;
    }
    let mut session = QemuSession::spawn();
    session.expect_output("rose>", READY_TIMEOUT);
    let mark = session.mark();
    session.send_line("ipcprobe b3 | cat");
    session.expect_output_since(mark, "rose>", B3_TIMEOUT);
    let report = session.content_since(mark);
    eprintln!("B3 REPORT START\n{report}\nB3 REPORT END");
    assert!(
        report.contains("IPCPROBE B3 main"),
        "the main task's line never reached the pipe, got:\n{report}"
    );
    assert!(
        report.contains("IPCPROBE B3 worker"),
        "the spawned task's line never reached the pipe, got:\n{report}"
    );
}

#[test]
fn b4_two_tasks_writing_one_pipe_lose_nothing() {
    if !tests_integration::arch::requires_roster_app(
        "ipcprobe",
        "b4_two_tasks_writing_one_pipe_lose_nothing",
    ) {
        return;
    }
    let mut session = QemuSession::spawn();
    session.expect_output("rose>", READY_TIMEOUT);
    let mark = session.mark();
    session.send_line("ipcprobe b4 | ipcprobe b4-slow");
    session.expect_output_since(mark, "rose>", B3_TIMEOUT);
    let report = session.content_since(mark);
    eprintln!("B4 REPORT START\n{report}\nB4 REPORT END");
    assert!(
        report.contains("IPCPROBE B4 main 500 worker 500 bytes 25780"),
        "a line of one of the two writers was lost or split, got:\n{report}"
    );
}

#[test]
fn b3_bench_completes_its_piped_lines() {
    if !tests_integration::arch::requires_roster_app(
        "ipcprobe",
        "b3_bench_completes_its_piped_lines",
    ) {
        return;
    }
    let mut session = QemuSession::spawn();
    session.expect_output("rose>", READY_TIMEOUT);
    let mark = session.mark();
    session.send_line("ipcprobe b3-bench | wc");
    session.expect_output_since(mark, "rose>", B3_TIMEOUT);
    let report = session.content_since(mark);
    let bench = report
        .lines()
        .find(|line| line.contains("IPCPROBE B3-BENCH"))
        .unwrap_or("no bench line");
    eprintln!("B3-BENCH {bench}");
    assert!(
        bench.contains(" ms"),
        "the bench never finished, got:\n{report}"
    );
    assert!(
        report.contains("500 2000 13390"),
        "wc never read the 500 lines, got:\n{report}"
    );
}

#[test]
fn b1b_unread_data_survives_a_later_write() {
    if !tests_integration::arch::requires_ne2k("b1b_unread_data_survives_a_later_write") {
        return;
    }
    let port = early_server();
    let mut session = QemuSession::spawn_ne2k_pci();
    bring_up_tcpd(&mut session);
    let mark = session.mark();
    session.run_command(
        &format!("ipcprobe b1b 10.0.2.2 {port}"),
        |delta| delta.contains("IPCPROBE B1B done"),
        5,
        B1B_TIMEOUT,
    );
    let report = session.content_since(mark);
    eprintln!("B1B REPORT START\n{report}\nB1B REPORT END");
    assert!(
        report.contains("IPCPROBE B1B data 5 early"),
        "the held data must survive the write that follows a timed-out read, got:\n{report}"
    );
    session.expect_output_since(mark, "rose>", SHELL_TIMEOUT);
}

#[test]
fn b1b_close_drains_the_held_data_of_its_cancelled_read() {
    if !tests_integration::arch::requires_ne2k(
        "b1b_close_drains_the_held_data_of_its_cancelled_read",
    ) {
        return;
    }
    let port = early_server();
    let mut session = QemuSession::spawn_ne2k_pci();
    bring_up_tcpd(&mut session);
    let mark = session.mark();
    session.run_command(
        &format!("ipcprobe b1b-close 10.0.2.2 {port}"),
        |delta| delta.contains("IPCPROBE B1B-CLOSE done"),
        5,
        B1B_TIMEOUT,
    );
    let report = session.content_since(mark);
    eprintln!("B1B-CLOSE REPORT START\n{report}\nB1B-CLOSE REPORT END");
    assert!(
        report.contains("IPCPROBE B1B-CLOSE closed"),
        "close must drain the held data instead of failing on a freed token, got:\n{report}"
    );
    session.expect_output_since(mark, "rose>", SHELL_TIMEOUT);
}
