use std::io::{ErrorKind, Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::{Duration, Instant};

use tests_integration::qemu::QemuSession;
use tests_integration::shared::{start_ipd, start_tcpd};

const BOOT_BUDGET: Duration = Duration::from_secs(240);
const COMMAND_BUDGET: Duration = Duration::from_secs(120);
const LISTEN_BUDGET: Duration = Duration::from_secs(15);
const ECHO_BUDGET: Duration = Duration::from_secs(30);
const LEASE_WAIT: Duration = Duration::from_secs(32);
const INPUT_ATTEMPTS: usize = 5;
const GUEST_PORT: u16 = 8_080;

fn free_host_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind to name a free host port");
    listener.local_addr()
        .expect("read the free host port")
        .port()
}

fn listening_needle() -> String {
    format!("tcp listening on {GUEST_PORT}")
}

fn start_listener(session: &mut QemuSession, mark: usize) {
    let output = session.run_command(
        &format!("tcp listen {GUEST_PORT}"),
        |delta| delta.contains(&listening_needle()),
        INPUT_ATTEMPTS,
        LISTEN_BUDGET,
    );
    assert!(
        output.contains(&listening_needle()),
        "the guest listener never came up\ntranscript:\n{}",
        session.content_since(mark)
    );
}

fn exchange(session: &mut QemuSession, mark: usize, host_port: u16, line: &str) -> Vec<u8> {
    let deadline = Instant::now() + ECHO_BUDGET;
    let mut echoed = Vec::new();
    while echoed.is_empty() && Instant::now() < deadline {
        let attempt = (|| -> Result<Vec<u8>, std::io::Error> {
            let mut stream = std::net::TcpStream::connect(("127.0.0.1", host_port))?;
            stream.set_read_timeout(Some(Duration::from_millis(500)))?;
            stream.write_all(line.as_bytes())?;
            let mut got = Vec::new();
            while got.len() < line.len() {
                let mut chunk = [0u8; 256];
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
            Ok(bytes) => echoed = bytes,
            Err(error) if error.kind() == ErrorKind::ConnectionReset => {
                thread::sleep(Duration::from_millis(250));
            }
            Err(error) => panic!("the echo exchange failed: {error}"),
        }
    }
    assert!(
        !echoed.is_empty(),
        "the guest listener never echoed the host line\ntranscript:\n{}",
        session.content_since(mark)
    );
    echoed
}

#[test]
fn tcp_listen_serves_the_forwarded_port_and_frees_it_again() {
    if !tests_integration::arch::requires_ne2k("tcp_listen_serves_the_forwarded_port") {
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
    start_listener(&mut session, mark);
    let echoed = exchange(&mut session, mark, host_port, "hello-listen\n");
    assert_eq!(echoed, b"hello-listen\n", "the echo came back wrong");
    session.expect_output_since(mark, "rose>", ECHO_BUDGET);

    let mark = session.mark();
    start_listener(&mut session, mark);
    let echoed = exchange(&mut session, mark, host_port, "second-listen\n");
    assert_eq!(
        echoed,
        b"second-listen\n",
        "the second run on the same port never echoed"
    );
    session.expect_output_since(mark, "rose>", ECHO_BUDGET);
    let second_run = session.content_since(mark);
    assert!(
        !second_run.contains("PortInUse"),
        "the second run did not bind at once; a closing connection still owns the port\ntranscript:\n{second_run}"
    );

    let mark = session.mark();
    let third = session.run_command(
        &format!("tcp listen {GUEST_PORT}"),
        |delta| delta.contains(&listening_needle()),
        1,
        LISTEN_BUDGET,
    );
    assert!(
        third.contains(&listening_needle()),
        "the third listener never came up, so ^C would kill nothing\ntranscript:\n{}",
        session.content_since(mark)
    );
    session.send_key('\x03');
    let mark = session.mark();
    session.expect_output_since(mark, "rose>", COMMAND_BUDGET);

    let held = session.run_command(
        &format!("tcp listen {GUEST_PORT}"),
        |delta| delta.contains("PortInUse"),
        1,
        COMMAND_BUDGET,
    );
    eprintln!("TCP LISTEN HELD START\n{held}\nTCP LISTEN HELD END");
    assert!(
        held.contains("PortInUse"),
        "the killed listener's port freed itself before the lease expired\n{held}"
    );

    thread::sleep(LEASE_WAIT);
    let mark = session.mark();
    start_listener(&mut session, mark);
    let echoed = exchange(&mut session, mark, host_port, "third-listen\n");
    assert_eq!(
        echoed,
        b"third-listen\n",
        "the port never freed itself once the lease expired"
    );
    session.expect_output_since(mark, "rose>", ECHO_BUDGET);
}

#[test]
fn tcp_listen_skips_a_silent_peer_and_serves_the_next() {
    if !tests_integration::arch::requires_ne2k("tcp_listen_skips_a_silent_peer") {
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
    start_listener(&mut session, mark);
    let silent = std::net::TcpStream::connect(("127.0.0.1", host_port))
        .expect("the silent peer connected");
    thread::sleep(Duration::from_millis(4_000));
    let echoed = exchange(&mut session, mark, host_port, "after-silent\n");
    assert_eq!(
        echoed,
        b"after-silent\n",
        "the guest never served the peer that spoke after the silent one\ntranscript:\n{}",
        session.content_since(mark)
    );
    session.expect_output_since(mark, "rose>", ECHO_BUDGET);
    let transcript = session.content_since(mark);
    assert!(
        !transcript.contains("Protocol"),
        "closing the timed-out stream must leave the listener channel clean\ntranscript:\n{transcript}"
    );
    drop(silent);
}
