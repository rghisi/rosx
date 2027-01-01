use std::io::{ErrorKind, Read, Write};
use std::net::TcpListener;
use std::net::TcpStream;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use tests_integration::qemu::QemuSession;
use tests_integration::shared::{start_ipd, start_tcpd};

const BOOT_BUDGET: Duration = Duration::from_secs(240);
const COMMAND_BUDGET: Duration = Duration::from_secs(120);
const STARTUP_BUDGET: Duration = Duration::from_secs(60);
const INPUT_ATTEMPTS: usize = 5;
const GUEST_PORT: u16 = 8_080;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const CLOSES_FIRST_REQUESTS: usize = 40;
const STALL_HOLD: Duration = Duration::from_secs(5);
const MEM_CONNECTIONS: usize = 4;

fn free_host_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind to name a free host port");
    listener
        .local_addr()
        .expect("read the free host port")
        .port()
}

fn server_name() -> &'static str {
    match std::env::var("ROSX_LOAD_SERVER").as_deref() {
        Ok("evhttpd") => "evhttpd",
        Ok("poolhttp") => "poolhttp",
        Ok("httpd") | Err(_) => "httpd",
        Ok(other) => panic!("ROSX_LOAD_SERVER must be httpd, evhttpd or poolhttp, got {other}"),
    }
}

fn server_command() -> String {
    let command = format!("/bin/{} {GUEST_PORT} /bin/cat", server_name());
    if server_name() == "poolhttp" {
        let workers = std::env::var("ROSX_LOAD_WORKERS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(8);
        assert!(
            (1..=24).contains(&workers),
            "ROSX_LOAD_WORKERS must be between 1 and 24, got {workers}"
        );
        format!("{command} {workers}")
    } else {
        command
    }
}

fn listening_needle() -> String {
    format!("{} listening on {GUEST_PORT}", server_name())
}

fn boot_server() -> (QemuSession, u16) {
    let host_port = free_host_port();
    let mut session = QemuSession::spawn_ne2k_pci_forward(host_port, GUEST_PORT);
    session.expect_output("rose>", BOOT_BUDGET);
    start_ipd(&mut session);
    start_tcpd(&mut session);
    session.run_command(
        "ip config 10.0.2.15/24 gw 10.0.2.2",
        |delta| delta.contains("ip configured 10.0.2.15/24 gw 10.0.2.2"),
        INPUT_ATTEMPTS,
        COMMAND_BUDGET,
    );
    let mark = session.mark();
    let output = session.run_command(
        &format!("{} &", server_command()),
        |delta| delta.contains(&listening_needle()),
        INPUT_ATTEMPTS,
        STARTUP_BUDGET,
    );
    assert!(
        output.contains(&listening_needle()),
        "the guest server never came up\ntranscript:\n{}",
        session.content_since(mark)
    );
    (session, host_port)
}

fn require_ab(case: &str) {
    if Command::new("ab").arg("-h").output().is_err() {
        panic!(
            "{case}: ApacheBench (ab) is not installed or will not run; \
             install apache2-utils, see docs/decisions/tcp-load-test-uses-apachebench.md"
        );
    }
}

struct AbReport {
    concurrency: u32,
    elapsed: Duration,
    stdout: String,
}

fn run_ab(
    host_port: u16,
    concurrency: u32,
    path: &'static str,
    requests: u32,
    timeout_s: u32,
) -> AbReport {
    let url = format!("http://127.0.0.1:{host_port}{path}");
    let started = Instant::now();
    let output = Command::new("ab")
        .args([
            "-n",
            &requests.to_string(),
            "-c",
            &concurrency.to_string(),
            "-s",
            &timeout_s.to_string(),
            &url,
        ])
        .output()
        .expect("run ab");
    let elapsed = started.elapsed();
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let report = AbReport {
        concurrency,
        elapsed,
        stdout,
    };
    eprintln!(
        "LOAD ab -n {requests} -c {c} -s {timeout_s} {url} -> {:.1}s",
        report.elapsed.as_secs_f64(),
        c = report.concurrency
    );
    for line in report.stdout.lines() {
        if line.starts_with("Complete requests")
            || line.starts_with("Failed requests")
            || line.starts_with("Requests per second")
            || line.starts_with("Time per request")
            || line.starts_with("  50%")
            || line.starts_with("  99%")
        {
            eprintln!("LOAD   {line}");
        }
    }
    if !report.stdout.contains("Complete requests") {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let tail: Vec<&str> = stderr.lines().rev().take(8).collect();
        eprintln!("LOAD   ab printed no summary; stderr tail:");
        for line in tail.into_iter().rev() {
            eprintln!("LOAD   | {line}");
        }
    }
    report
}

fn get_half_close(host_port: u16, path: &str) -> Result<Option<Vec<u8>>, std::io::Error> {
    let mut stream = TcpStream::connect(("127.0.0.1", host_port))?;
    stream.set_read_timeout(Some(REQUEST_TIMEOUT))?;
    stream.write_all(format!("GET {path} HTTP/1.0\r\n\r\n").as_bytes())?;
    stream.shutdown(std::net::Shutdown::Write)?;
    let mut got = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => return Ok(Some(got)),
            Ok(count) => got.extend_from_slice(&chunk[..count]),
            Err(error)
                if error.kind() == ErrorKind::WouldBlock || error.kind() == ErrorKind::TimedOut =>
            {
                return Ok(None);
            }
            Err(error) => return Err(error),
        }
    }
}

fn get_whole(host_port: u16, path: &str) -> Vec<u8> {
    let mut stream = TcpStream::connect(("127.0.0.1", host_port)).expect("connect for a whole GET");
    stream
        .set_read_timeout(Some(REQUEST_TIMEOUT))
        .expect("read timeout");
    stream
        .write_all(format!("GET {path} HTTP/1.0\r\n\r\n").as_bytes())
        .expect("write the request");
    let mut got = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => return got,
            Ok(count) => got.extend_from_slice(&chunk[..count]),
            Err(error) => panic!("the whole GET failed: {error}"),
        }
    }
}

fn percentile_ms(samples: &mut [Duration], percentile: f64) -> Option<f64> {
    if samples.is_empty() {
        return None;
    }
    samples.sort_by_key(|sample| sample.as_nanos());
    let index = ((samples.len() - 1) as f64 * percentile).ceil() as usize;
    Some(samples[index].as_secs_f64() * 1_000.0)
}

fn host_facts() {
    let cpu = std::fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|text| {
            text.lines()
                .find(|line| line.starts_with("model name"))
                .and_then(|line| line.splitn(2, ':').nth(1))
                .map(|model| model.trim().to_string())
        })
        .unwrap_or_else(|| "unknown".into());
    eprintln!("LOAD host cpu: {cpu}");
}

fn guest_diagnostics(session: &QemuSession, mark: usize) -> (usize, usize, usize) {
    let console = session.content_since(mark);
    let not_sent = console
        .lines()
        .filter(|line| line.contains("segment to ") && line.contains(" not sent:"))
        .count();
    let congested = console
        .lines()
        .filter(|line| line.contains("Congested"))
        .count();
    (not_sent, congested, session.mark())
}

#[test]
#[ignore]
fn limit_probe_measures_the_slot_limit() {
    if !tests_integration::arch::requires_ne2k("limit_probe") {
        return;
    }
    require_ab("limit_probe");
    host_facts();
    let (session, host_port) = boot_server();
    let mut mark = session.mark();
    for concurrency in [1u32, 8] {
        for path in ["/", "/file"] {
            run_ab(host_port, concurrency, path, 40, 120);
            let (lines, congested, next) = guest_diagnostics(&session, mark);
            mark = next;
            eprintln!(
                "LOAD   guest console: {lines} \"segment ... not sent\" line(s), {congested} \"Congested\" line(s) this cell"
            );
        }
    }
}

#[test]
#[ignore]
fn client_closes_first_counts_the_answers() {
    if !tests_integration::arch::requires_ne2k("client_closes_first") {
        return;
    }
    host_facts();
    let (_session, host_port) = boot_server();
    let started = Instant::now();
    let mut answered = 0usize;
    let mut timed_out = 0usize;
    let mut failed = 0usize;
    for index in 0..CLOSES_FIRST_REQUESTS {
        match get_half_close(host_port, "/") {
            Ok(Some(response)) if response.starts_with(b"HTTP/1.0 200") => answered += 1,
            Ok(Some(response)) => {
                failed += 1;
                eprintln!(
                    "CLOSES-FIRST request {index} answered {}",
                    String::from_utf8_lossy(&response[..response.len().min(40)])
                );
            }
            Ok(None) => timed_out += 1,
            Err(error) => {
                failed += 1;
                eprintln!("CLOSES-FIRST request {index} failed: {error}");
            }
        }
    }
    eprintln!(
        "CLOSES-FIRST {} requests: {answered} answered 200, {timed_out} timed out, {failed} failed, {}s elapsed",
        CLOSES_FIRST_REQUESTS,
        started.elapsed().as_secs_f64()
    );
}

#[test]
#[ignore]
fn the_file_route_is_byte_identical_to_the_host_elf() {
    if !tests_integration::arch::requires_ne2k("content_check") {
        return;
    }
    host_facts();
    let (_session, host_port) = boot_server();
    let response = get_whole(host_port, "/file");
    let split = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("the response carries a head");
    let body = &response[split + 4..];
    let host_elf = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("target")
        .join(tests_integration::arch::current().facts().user_dir_name)
        .join("release")
        .join("cat");
    let host_bytes = std::fs::read(&host_elf)
        .unwrap_or_else(|error| panic!("read {}: {error}", host_elf.display()));
    eprintln!(
        "CONTENT guest {} bytes, host {} ({}), identical: {}",
        body.len(),
        host_bytes.len(),
        host_elf.display(),
        body == host_bytes.as_slice()
    );
    assert_eq!(
        body,
        host_bytes.as_slice(),
        "the disk copy of cat is not byte-identical to the host ELF"
    );
}

#[test]
#[ignore]
fn the_service_survives_stalled_clients() {
    if !tests_integration::arch::requires_ne2k("stall") {
        return;
    }
    require_ab("stall");
    host_facts();
    let (session, host_port) = boot_server();
    let mut mark = session.mark();
    for held in [1usize, 4, 16] {
        let mut stalled = Vec::new();
        for _ in 0..held {
            match TcpStream::connect(("127.0.0.1", host_port)) {
                Ok(stream) => stalled.push(stream),
                Err(error) => eprintln!("STALL connect failed while holding {held}: {error}"),
            }
        }
        std::thread::sleep(STALL_HOLD);
        run_ab(host_port, 1, "/", 40, 30);
        let (lines, congested, next) = guest_diagnostics(&session, mark);
        mark = next;
        eprintln!(
            "LOAD   guest console: {lines} \"segment ... not sent\" line(s), {congested} \"Congested\" line(s) this cell"
        );
        eprintln!("STALL with {held} silent connections held");
        drop(stalled);
        std::thread::sleep(Duration::from_secs(1));
    }
}

#[test]
#[ignore]
fn the_matrix_measures_throughput_at_every_concurrency() {
    if !tests_integration::arch::requires_ne2k("matrix") {
        return;
    }
    require_ab("matrix");
    host_facts();
    let requests: u32 = std::env::var("ROSX_LOAD_REQUESTS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(1_000);
    let (session, host_port) = boot_server();
    let mut mark = session.mark();
    for concurrency in [1u32, 4, 8, 16, 32, 64] {
        for path in ["/", "/file"] {
            run_ab(host_port, concurrency, path, requests, 60);
            let (lines, congested, next) = guest_diagnostics(&session, mark);
            mark = next;
            eprintln!(
                "LOAD   guest console: {lines} \"segment ... not sent\" line(s), {congested} \"Congested\" line(s) this cell"
            );
        }
    }
}

#[test]
#[ignore]
fn mixed_root_and_file_load() {
    if !tests_integration::arch::requires_ne2k("mixed_load") {
        return;
    }
    require_ab("mixed_load");
    host_facts();
    let (session, host_port) = boot_server();
    let mark = session.mark();
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = Arc::clone(&stop);
    let worker_started = Instant::now();
    let worker = thread::spawn(move || {
        let mut completed = 0usize;
        let mut failed = 0usize;
        let mut samples = Vec::new();
        while !worker_stop.load(Ordering::Relaxed) {
            let started = Instant::now();
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                get_whole(host_port, "/file")
            }));
            match result {
                Ok(response) if response.starts_with(b"HTTP/1.0 200") => {
                    completed += 1;
                    samples.push(started.elapsed());
                }
                _ => failed += 1,
            }
        }
        (completed, failed, samples)
    });
    run_ab(host_port, 1, "/", 40, 120);
    stop.store(true, Ordering::Relaxed);
    let (completed, failed, mut samples) = worker.join().expect("the file-loop client panicked");
    let elapsed = worker_started.elapsed();
    let elapsed_s = elapsed.as_secs_f64();
    let rate = if elapsed.is_zero() {
        0.0
    } else {
        completed as f64 / elapsed.as_secs_f64()
    };
    let p50 = percentile_ms(&mut samples, 0.50);
    let p99 = percentile_ms(&mut samples, 0.99);
    if let (Some(p50), Some(p99)) = (p50, p99) {
        eprintln!(
            "LOAD mixed file-loop: {completed} completed, {failed} failed, {rate:.2} req/s in {elapsed_s:.1}s, p50 {p50:.1} ms, p99 {p99:.1} ms"
        );
    } else {
        eprintln!(
            "LOAD mixed file-loop: {completed} completed, {failed} failed, {rate:.2} req/s in {elapsed_s:.1}s, no complete samples"
        );
    }
    let (lines, congested, _) = guest_diagnostics(&session, mark);
    eprintln!(
        "LOAD   guest console: {lines} \"segment ... not sent\" line(s), {congested} \"Congested\" line(s) this cell"
    );
}

#[test]
#[ignore]
fn memory_moves_with_held_connections() {
    if !tests_integration::arch::requires_ne2k("memory") {
        return;
    }
    host_facts();
    let (mut session, host_port) = boot_server();
    let idle = free_kib(&mut session);
    let mut held = Vec::new();
    for _ in 0..MEM_CONNECTIONS {
        held.push(TcpStream::connect(("127.0.0.1", host_port)).expect("connect to hold"));
    }
    std::thread::sleep(STALL_HOLD);
    let loaded = free_kib(&mut session);
    eprintln!(
        "MEMORY idle free {idle} KiB, {MEM_CONNECTIONS} held connections free {loaded} KiB, delta {} KiB",
        idle.saturating_sub(loaded)
    );
    drop(held);
}

fn free_kib(session: &mut QemuSession) -> u64 {
    let mark = session.mark();
    session.send_line("mem");
    session.expect_output_since(mark, "uptime:", COMMAND_BUDGET);
    let report = session.content_since(mark);
    let line = report
        .lines()
        .find(|line| line.trim_start().starts_with("free:"))
        .expect("the snapshot carries a free line");
    line.split_whitespace()
        .nth(1)
        .expect("the free line carries a KiB count")
        .parse()
        .expect("the free count is a number")
}
