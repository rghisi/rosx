#![no_std]

extern crate alloc;

use tcp::parse_arguments;
use tcp_protocol::client::{TcpClientError, TcpStream};
use usrlib::help;
use usrlib::help::Spec;
use usrlib::println;

const READ_CHUNK_BYTES: usize = 1024;
const EOF_WAIT_MS: u64 = 2_000;
const LINE_END: &str = "\r\n";

const SPEC: Spec = Spec {
    name: "tcp",
    summary: "connect to a TCP server, send one optional line and print the reply",
    usage: &["tcp <ip> <port> [text]"],
    commands: &[],
    examples: &["tcp 10.0.2.2 7 echo hello"],
};

fn report(error: &TcpClientError) {
    match error {
        TcpClientError::NoService => println!("tcp no service"),
        TcpClientError::NotConfigured => println!("tcp not configured"),
        TcpClientError::Refused => println!("tcp refused"),
        TcpClientError::Timeout => println!("tcp timed out"),
        TcpClientError::Unreachable => println!("tcp unreachable"),
        other => println!("tcp failed: {other:?}"),
    }
}

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    let requested: &[&str] = if arguments.is_empty() {
        &[]
    } else {
        &arguments[1..]
    };
    if requested.is_empty() {
        println!("{}", help::render(&SPEC, help::Topic::Overview));
        return;
    }
    let Some(parsed) = parse_arguments(requested) else {
        println!("{}", tcp::USAGE);
        return;
    };
    let mut stream = match TcpStream::connect(parsed.address, parsed.port) {
        Ok(stream) => stream,
        Err(error) => {
            report(&error);
            return;
        }
    };
    if let Some(text) = &parsed.text {
        let mut payload = text.clone();
        payload.push_str(LINE_END);
        match stream.write(payload.as_bytes()) {
            Ok(_) => {}
            Err(error) => {
                report(&error);
                return;
            }
        }
    }
    let mut buffer = [0u8; READ_CHUNK_BYTES];
    loop {
        match stream.read_timeout(&mut buffer, EOF_WAIT_MS) {
            Ok(Some(count)) => {
                if count == 0 {
                    break;
                }
                match core::str::from_utf8(&buffer[..count]) {
                    Ok(text) => println!("{}", text),
                    Err(_) => println!("<binary>"),
                }
            }
            Ok(None) => break,
            Err(error) => {
                report(&error);
                return;
            }
        }
    }
    let _ = stream.close();
}
