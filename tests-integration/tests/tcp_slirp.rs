use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use tests_integration::qemu::QemuSession;
use tests_integration::shared::{start_ipd, start_tcpd};

const BOOT_BUDGET: Duration = Duration::from_secs(240);
const COMMAND_BUDGET: Duration = Duration::from_secs(120);
const TCP_BUDGET: Duration = Duration::from_secs(30);
const INPUT_ATTEMPTS: usize = 5;
const SEEN_BUDGET: Duration = Duration::from_secs(30);
const HOLD_OPEN: Duration = Duration::from_secs(6);

fn echo_server() -> (u16, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind the host echo listener");
    let port = listener.local_addr().expect("read the echo port").port();
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let mut line = String::new();
        if BufReader::new(&stream).read_line(&mut line).is_ok() {
            if line.ends_with('\n') {
                line.pop();
            }
            if line.ends_with('\r') {
                line.pop();
            }
            let _ = stream.write_all(format!("echo: {line}").as_bytes());
            let _ = stream.flush();
            let _ = sender.send(line);
        }
        drop(stream);
    });
    (port, receiver)
}

fn closed_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind to name a closed port");
    listener.local_addr().expect("read the closed port").port()
}

fn hold_echo_server() -> (u16, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind the hold echo listener");
    let port = listener.local_addr().expect("read the hold port").port();
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                return;
            };
            let sender = sender.clone();
            thread::spawn(move || {
                let mut line = String::new();
                if BufReader::new(&stream).read_line(&mut line).is_ok() {
                    if line.ends_with('\n') {
                        line.pop();
                    }
                    if line.ends_with('\r') {
                        line.pop();
                    }
                    let _ = stream.write_all(format!("echo: {line}").as_bytes());
                    let _ = stream.flush();
                    let _ = sender.send(line);
                }
                thread::sleep(HOLD_OPEN);
            });
        }
    });
    (port, receiver)
}

#[test]
fn tcp_crosses_slirp_to_the_host() {
    if !tests_integration::arch::requires_ne2k("tcp_crosses_slirp_to_the_host") {
        return;
    }
    let (port, seen) = echo_server();
    let refused_port = closed_port();

    let mut session = QemuSession::spawn_ne2k_pci();
    session.expect_output("rose>", BOOT_BUDGET);
    start_ipd(&mut session);

    session.run_command(
        "ip config 10.0.2.15/24 gw 10.0.2.2",
        |delta| delta.contains("ip configured 10.0.2.15/24 gw 10.0.2.2"),
        INPUT_ATTEMPTS,
        COMMAND_BUDGET,
    );
    start_tcpd(&mut session);

    let exchange = session.run_command(
        &format!("tcp 10.0.2.2 {port} hello-tcpd"),
        |delta| delta.contains("echo: hello-tcpd"),
        INPUT_ATTEMPTS,
        TCP_BUDGET,
    );
    eprintln!("TCP SLIRP EXCHANGE START\n{exchange}\nTCP SLIRP EXCHANGE END");
    assert!(
        exchange.contains("echo: hello-tcpd"),
        "the guest tcp never got the host echo\n{exchange}"
    );

    let line = seen
        .recv_timeout(SEEN_BUDGET)
        .expect("the host echo server never saw the guest line");
    assert_eq!(line, "hello-tcpd", "the host echo server saw the wrong line");

    let (hold_port, hold_seen) = hold_echo_server();
    let cancelled = session.run_command(
        &format!("tcp 10.0.2.2 {hold_port} cancel-while-parked"),
        |delta| delta.contains("echo: cancel-while-parked"),
        INPUT_ATTEMPTS,
        TCP_BUDGET,
    );
    eprintln!(
        "TCP SLIRP CANCELLED-PARK START\n{cancelled}\nTCP SLIRP CANCELLED-PARK END"
    );
    assert!(
        cancelled.contains("echo: cancel-while-parked"),
        "the guest never got the held echo that forces the read timeout\n{cancelled}"
    );
    let prompt = session.mark();
    session.expect_output_since(prompt, "rose>", TCP_BUDGET);
    let survivor = session.run_command(
        &format!("tcp 10.0.2.2 {hold_port} second-stream"),
        |delta| delta.contains("echo: second-stream"),
        INPUT_ATTEMPTS,
        TCP_BUDGET,
    );
    eprintln!("TCP SLIRP SECOND-STREAM START\n{survivor}\nTCP SLIRP SECOND-STREAM END");
    assert!(
        survivor.contains("echo: second-stream"),
        "the daemon did not survive the cancelled pending future and the drained messages\n{survivor}"
    );
    let prompt = session.mark();
    session.expect_output_since(prompt, "rose>", TCP_BUDGET);
    assert_eq!(
        hold_seen
            .recv_timeout(SEEN_BUDGET)
            .expect("the hold listener never saw the first line"),
        "cancel-while-parked"
    );
    assert_eq!(
        hold_seen
            .recv_timeout(SEEN_BUDGET)
            .expect("the hold listener never saw the second line"),
        "second-stream"
    );

    let prompt = session.mark();
    let ping = session.run_command(
        "ip ping 10.0.2.2 2",
        |delta| delta.contains("% loss"),
        INPUT_ATTEMPTS,
        COMMAND_BUDGET,
    );
    eprintln!("TCP SLIRP PING START\n{ping}\nTCP SLIRP PING END");
    assert!(
        ping.contains("2 received"),
        "the protocol claim starved or stole ICMP\n{ping}"
    );
    session.expect_output_since(prompt, "rose>", TCP_BUDGET);

    let refused = session.run_command(
        &format!("tcp 10.0.2.2 {refused_port} probe"),
        |delta| delta.contains("tcp refused"),
        INPUT_ATTEMPTS,
        TCP_BUDGET,
    );
    eprintln!("TCP SLIRP REFUSED START\n{refused}\nTCP SLIRP REFUSED END");
    assert!(
        refused.contains("tcp refused"),
        "a SYN to a closed host port never came back refused\n{refused}"
    );
}
