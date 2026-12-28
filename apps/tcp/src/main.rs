#![no_std]

extern crate alloc;

use tcp::{Arguments, parse_arguments};
use tcp_protocol::client::{TcpClientError, TcpListener, TcpStream};
use usrlib::help;
use usrlib::help::Spec;
use usrlib::println;

const READ_CHUNK_BYTES: usize = 1024;
const EOF_WAIT_MS: u64 = 2_000;
const SILENT_PEER_MS: u64 = 2_000;
const LINE_END: &str = "\r\n";

const SPEC: Spec = Spec {
    name: "tcp",
    summary: "connect to a TCP server, send one optional line and print the reply; or listen on a port, echo the first arrival and exit, skipping peers that stay silent",
    usage: &["tcp <ip> <port> [text]", "tcp listen <port>"],
    commands: &[],
    examples: &["tcp 10.0.2.2 7 echo hello", "tcp listen 8080"],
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

fn listen(port: u16) {
    let mut listener = match TcpListener::bind(port) {
        Ok(listener) => listener,
        Err(error) => {
            report(&error);
            return;
        }
    };
    println!("tcp listening on {port}");
    loop {
        let (mut stream, _address, _peer_port) = match listener.accept() {
            Ok(accepted) => accepted,
            Err(error) => {
                report(&error);
                return;
            }
        };
        let mut buffer = [0u8; READ_CHUNK_BYTES];
        match stream.read_timeout(&mut buffer, SILENT_PEER_MS) {
            Ok(Some(count)) if count > 0 => {
                if let Err(error) = stream.write(&buffer[..count]) {
                    report(&error);
                }
                let _ = stream.close();
                break;
            }
            Ok(None) => {
                let _ = stream.close();
                continue;
            }
            Ok(_) => {
                let _ = stream.close();
                break;
            }
            Err(error) => {
                report(&error);
                break;
            }
        }
    }
    let _ = listener.close();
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
    match parsed {
        Arguments::Listen { port } => listen(port),
        Arguments::Connect {
            address,
            port,
            text,
        } => connect(address, port, text.as_deref()),
    }
}

fn connect(address: [u8; 4], port: u16, text: Option<&str>) {
    let mut stream = match TcpStream::connect(address, port) {
        Ok(stream) => stream,
        Err(error) => {
            report(&error);
            return;
        }
    };
    if let Some(text) = text {
        let mut payload = alloc::vec::Vec::with_capacity(text.len() + LINE_END.len());
        payload.extend_from_slice(text.as_bytes());
        payload.extend_from_slice(LINE_END.as_bytes());
        match stream.write(&payload) {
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
