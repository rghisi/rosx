use std::io::{ErrorKind, Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::{Duration, Instant};

use tests_integration::qemu::QemuSession;
use tests_integration::shared::{start_ipd, start_tcpd};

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

#[test]
fn httpd_serves_the_root_the_file_and_a_404() {
    if !tests_integration::arch::requires_ne2k("httpd_serves") {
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
    assert!(
        file.starts_with(b"HTTP/1.0 200 OK\r\n"),
        "the file request did not answer 200"
    );
    let split = file
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("the file response carries a head");
    let body = &file[split + 4..];
    let declared = content_length(&file[..split])
        .expect("the file response carries Content-Length");
    assert_eq!(
        declared as usize,
        body.len(),
        "Content-Length disagrees with the body"
    );
    assert!(!body.is_empty(), "the file came back empty");

    let missing = http_get(host_port, "/nope");
    assert_eq!(missing, NOT_FOUND_RESPONSE, "the unknown path did not answer 404");
}
