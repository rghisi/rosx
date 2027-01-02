#![feature(tcp_linger)]

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use tests_integration::qemu::QemuSession;
use tests_integration::shared::{process_names, start_ipd, start_tcpd};

const BOOT_BUDGET: Duration = Duration::from_secs(240);
const COMMAND_BUDGET: Duration = Duration::from_secs(120);
const STARTUP_BUDGET: Duration = Duration::from_secs(60);
const EXCHANGE_BUDGET: Duration = Duration::from_secs(30);
const INPUT_ATTEMPTS: usize = 5;
const GUEST_PORT: u16 = 8_080;
const ROOT_RESPONSE: &[u8] =
    b"HTTP/1.0 200 OK\r\nContent-Length: 17\r\nConnection: close\r\n\r\nhello from httpd\n";
const NOT_FOUND_RESPONSE: &[u8] =
    b"HTTP/1.0 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

fn free_host_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind to name a free host port");
    listener
        .local_addr()
        .expect("read the free host port")
        .port()
}

fn listening_needle() -> String {
    format!("httpd listening on {GUEST_PORT}")
}

fn ev_listening_needle() -> String {
    format!("evhttpd listening on {GUEST_PORT}")
}

fn pool_listening_needle() -> String {
    format!("poolhttp listening on {GUEST_PORT}")
}

fn content_length(head: &[u8]) -> Option<u64> {
    let needle = b"Content-Length: ";
    let start = head
        .windows(needle.len())
        .position(|window| window == needle)?
        + needle.len();
    let end = head[start..].iter().position(|byte| *byte == b'\r')? + start;
    core::str::from_utf8(&head[start..end]).ok()?.parse().ok()
}

fn http_get(host_port: u16, path: &str) -> Vec<u8> {
    let deadline = Instant::now() + EXCHANGE_BUDGET;
    let mut response = Vec::new();
    while response.is_empty() && Instant::now() < deadline {
        let attempt = (|| -> Result<Vec<u8>, std::io::Error> {
            let mut stream = std::net::TcpStream::connect(("127.0.0.1", host_port))?;
            stream.set_read_timeout(Some(Duration::from_millis(500)))?;
            stream.write_all(format!("GET {path} HTTP/1.0\r\n\r\n").as_bytes())?;
            let mut got = Vec::new();
            let mut chunk = [0u8; 1024];
            loop {
                if Instant::now() >= deadline {
                    panic!("the guest httpd never finished the request for {path}");
                }
                match stream.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(count) => got.extend_from_slice(&chunk[..count]),
                    Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                    Err(error) => return Err(error),
                }
            }
            Ok(got)
        })();
        match attempt {
            Ok(bytes) => response = bytes,
            Err(error) if error.kind() == ErrorKind::ConnectionReset => {
                thread::sleep(Duration::from_millis(250));
            }
            Err(error) => panic!("the HTTP exchange failed: {error}"),
        }
    }
    assert!(
        !response.is_empty(),
        "the guest httpd never answered the request for {path}"
    );
    response
}

fn reset_connection(host_port: u16, delay: Duration) {
    let stream = TcpStream::connect(("127.0.0.1", host_port)).expect("connect a reset client");
    thread::sleep(delay);
    stream
        .set_linger(Some(Duration::ZERO))
        .expect("request a reset on drop");
    drop(stream);
}

fn assert_file_response(response: &[u8]) {
    assert!(
        response.starts_with(b"HTTP/1.0 200 OK\r\n"),
        "the file request did not answer 200"
    );
    let split = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("the file response carries a head");
    let body = &response[split + 4..];
    let declared =
        content_length(&response[..split]).expect("the file response carries Content-Length");
    assert_eq!(
        declared as usize,
        body.len(),
        "Content-Length disagrees with the body"
    );
    assert!(!body.is_empty(), "the file came back empty");
}

#[test]
fn httpd_serves_the_root_the_file_and_a_404() {
    if !tests_integration::arch::requires_ne2k("httpd_serves") {
        return;
    }
    let host_port = free_host_port();
    let mut session = QemuSession::spawn_ne2k_pci_forward(host_port, GUEST_PORT);
    session.expect_output("rose>", BOOT_BUDGET);
    start_ipd(&mut session);
    session.run_command(
        "ip config 10.0.2.15/24 gw 10.0.2.2",
        |delta| delta.contains("ip configured 10.0.2.15/24 gw 10.0.2.2"),
        INPUT_ATTEMPTS,
        COMMAND_BUDGET,
    );
    start_tcpd(&mut session);

    let mark = session.mark();
    let output = session.run_command(
        &format!("/bin/httpd {GUEST_PORT} /bin/cat &"),
        |delta| delta.contains(&listening_needle()),
        INPUT_ATTEMPTS,
        STARTUP_BUDGET,
    );
    assert!(
        output.contains(&listening_needle()),
        "httpd never came up\ntranscript:\n{}",
        session.content_since(mark)
    );

    let root = http_get(host_port, "/");
    assert_eq!(root, ROOT_RESPONSE, "the fixed body came back wrong");

    let file = http_get(host_port, "/file");
    assert_file_response(&file);

    let missing = http_get(host_port, "/nope");
    assert_eq!(
        missing, NOT_FOUND_RESPONSE,
        "the unknown path did not answer 404"
    );
}

#[test]
fn evhttpd_serves_concurrently_and_expires_a_silent_head() {
    if !tests_integration::arch::requires_ne2k("evhttpd_serves") {
        return;
    }
    let host_port = free_host_port();
    let mut session = QemuSession::spawn_ne2k_pci_forward(host_port, GUEST_PORT);
    session.expect_output("rose>", BOOT_BUDGET);
    start_ipd(&mut session);
    session.run_command(
        "ip config 10.0.2.15/24 gw 10.0.2.2",
        |delta| delta.contains("ip configured 10.0.2.15/24 gw 10.0.2.2"),
        INPUT_ATTEMPTS,
        COMMAND_BUDGET,
    );
    start_tcpd(&mut session);

    let mark = session.mark();
    let output = session.run_command(
        &format!("/bin/evhttpd {GUEST_PORT} /bin/cat &"),
        |delta| delta.contains(&ev_listening_needle()),
        INPUT_ATTEMPTS,
        STARTUP_BUDGET,
    );
    assert!(
        output.contains(&ev_listening_needle()),
        "evhttpd never came up\ntranscript:\n{}",
        session.content_since(mark)
    );

    assert_eq!(http_get(host_port, "/"), ROOT_RESPONSE);
    assert_file_response(&http_get(host_port, "/file"));
    assert_eq!(http_get(host_port, "/nope"), NOT_FOUND_RESPONSE);

    let silent = TcpStream::connect(("127.0.0.1", host_port)).expect("connect a silent client");
    silent
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("set the silent client timeout");
    let started = Instant::now();
    let root = http_get(host_port, "/");
    let elapsed = started.elapsed();
    assert_eq!(root, ROOT_RESPONSE);
    assert!(
        elapsed < Duration::from_secs(1),
        "the held silent connection delayed GET /: {elapsed:?}"
    );
    drop(silent);

    let mut clients = Vec::new();
    for _ in 0..8 {
        clients.push(thread::spawn(move || http_get(host_port, "/file")));
    }
    for client in clients {
        assert_file_response(&client.join().expect("a concurrent client panicked"));
    }

    let mut deadline_silent = TcpStream::connect(("127.0.0.1", host_port))
        .expect("connect a client for the head deadline");
    deadline_silent
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("set the deadline client timeout");
    let started = Instant::now();
    let mut chunk = [0u8; 1024];
    loop {
        match deadline_silent.read(&mut chunk) {
            Ok(0) => break,
            Ok(_) => panic!("a silent connection sent data"),
            Err(error) if error.kind() == ErrorKind::ConnectionReset => break,
            Err(error) => panic!("the silent connection did not close: {error}"),
        }
    }
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_secs(3),
        "the silent connection closed before the head deadline: {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_secs(10),
        "the silent connection outlived the head deadline: {elapsed:?}"
    );
}

#[test]
fn poolhttp_serves_concurrently_and_cleans_up() {
    if !tests_integration::arch::requires_ne2k("poolhttp_serves")
        || !tests_integration::arch::requires_roster_app("poolhttp", "poolhttp_serves")
    {
        return;
    }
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
        &format!("/bin/poolhttp {GUEST_PORT} /bin/cat 2"),
        |delta| delta.contains(&pool_listening_needle()),
        INPUT_ATTEMPTS,
        STARTUP_BUDGET,
    );
    assert!(
        output.contains(&pool_listening_needle()),
        "poolhttp never came up\ntranscript:\n{}",
        session.content_since(mark)
    );

    assert_eq!(http_get(host_port, "/"), ROOT_RESPONSE);
    assert_file_response(&http_get(host_port, "/file"));
    assert_eq!(http_get(host_port, "/nope"), NOT_FOUND_RESPONSE);

    for delay in [Duration::ZERO, Duration::from_millis(1), Duration::from_millis(5)] {
        reset_connection(host_port, delay);
    }
    assert_eq!(http_get(host_port, "/"), ROOT_RESPONSE);

    let silent = TcpStream::connect(("127.0.0.1", host_port)).expect("connect a silent client");
    silent
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("set the silent client timeout");
    let started = Instant::now();
    let root = http_get(host_port, "/");
    let elapsed = started.elapsed();
    assert_eq!(root, ROOT_RESPONSE);
    assert!(
        elapsed < Duration::from_secs(1),
        "the held silent connection delayed GET /: {elapsed:?}"
    );
    drop(silent);
    thread::sleep(Duration::from_millis(100));

    let mut clients = Vec::new();
    for _ in 0..8 {
        clients.push(thread::spawn(move || http_get(host_port, "/file")));
    }
    for client in clients {
        assert_file_response(&client.join().expect("a concurrent client panicked"));
    }

    let mut deadline_silent = TcpStream::connect(("127.0.0.1", host_port))
        .expect("connect a client for the head deadline");
    deadline_silent
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("set the deadline client timeout");
    let started = Instant::now();
    let mut chunk = [0u8; 1024];
    loop {
        match deadline_silent.read(&mut chunk) {
            Ok(0) => break,
            Ok(_) => panic!("a silent connection sent data"),
            Err(error) if error.kind() == ErrorKind::ConnectionReset => break,
            Err(error) => panic!("the silent connection did not close: {error}"),
        }
    }
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_secs(3),
        "the silent connection closed before the head deadline: {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_secs(10),
        "the silent connection outlived the head deadline: {elapsed:?}"
    );

    let interrupt_mark = session.mark();
    session.send_key('\x03');
    session.expect_output_since(interrupt_mark, "^C", COMMAND_BUDGET);
    session.expect_output_since(interrupt_mark, "rose>", COMMAND_BUDGET);

    let ps_mark = session.mark();
    let _ = session.run_command(
        "ps",
        |delta| delta.contains("processes,"),
        1,
        COMMAND_BUDGET,
    );
    session.expect_output_since(ps_mark, "rose>", COMMAND_BUDGET);
    let report = session.content_since(ps_mark);
    assert!(
        !process_names(&report).contains("poolhttp"),
        "Ctrl-C left a poolhttp thread in ps:\n{report}"
    );

    let held = session.run_command(
        &format!("/bin/poolhttp {GUEST_PORT} /bin/cat 2"),
        |delta| delta.contains("PortInUse"),
        1,
        COMMAND_BUDGET,
    );
    assert!(
        held.contains("PortInUse"),
        "the killed server's port freed itself before the lease expired\n{held}"
    );

    thread::sleep(Duration::from_secs(32));
    let mark = session.mark();
    let output = session.run_command(
        &format!("/bin/poolhttp {GUEST_PORT} /bin/cat 2"),
        |delta| delta.contains(&pool_listening_needle()),
        INPUT_ATTEMPTS,
        STARTUP_BUDGET,
    );
    assert!(
        output.contains(&pool_listening_needle()),
        "poolhttp never rebound after the lease\ntranscript:\n{}",
        session.content_since(mark)
    );
    let interrupt_mark = session.mark();
    session.send_key('\x03');
    session.expect_output_since(interrupt_mark, "rose>", COMMAND_BUDGET);
}
