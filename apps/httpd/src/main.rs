#![no_std]

extern crate alloc;

use alloc::vec::Vec;
use http_protocol::{Parse, Request, Status, encode_response_head, parse_request_head};
use tcp_protocol::client::{TcpListener, TcpStream};
use usrlib::help;
use usrlib::help::Spec;
use usrlib::println;
use vfs_protocol::client::Vfs;

const ROOT_BODY: &[u8] = b"hello from httpd\n";
const HEAD_READ_TIMEOUT_MS: u64 = 2_000;
const READ_CHUNK_BYTES: usize = 1024;

const SPEC: Spec = Spec {
    name: "httpd",
    summary: "serve HTTP one connection at a time: / answers a fixed body, /file answers the named file",
    usage: &["httpd <port> <file>"],
    commands: &[],
    examples: &["httpd 8080 /bin/cat"],
};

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
    if requested.len() != 2 {
        println!("{}", help::render(&SPEC, help::Topic::Overview));
        return;
    }
    let Ok(port) = requested[0].parse::<u16>() else {
        println!("{}", help::render(&SPEC, help::Topic::Overview));
        return;
    };
    if port == 0 {
        println!("{}", help::render(&SPEC, help::Topic::Overview));
        return;
    }
    serve(port, requested[1]);
}

fn serve(port: u16, file: &str) {
    let vfs = match Vfs::connect() {
        Ok(vfs) => vfs,
        Err(error) => {
            println!("httpd no filesystem service: {error:?}");
            return;
        }
    };
    let mut listener = match TcpListener::bind(port) {
        Ok(listener) => listener,
        Err(error) => {
            println!("httpd failed to listen: {error:?}");
            vfs.disconnect();
            return;
        }
    };
    println!("httpd listening on {port}");
    loop {
        let (mut stream, _, _) = match listener.accept() {
            Ok(accepted) => accepted,
            Err(error) => {
                println!("httpd accept failed: {error:?}");
                break;
            }
        };
        let head = read_head(&mut stream);
        match parse_request_head(&head) {
            Parse::Request(request) => respond(&mut stream, &vfs, file, &request),
            Parse::BadRequest => send(&mut stream, Status::BadRequest, b""),
            Parse::MethodNotAllowed => send(&mut stream, Status::MethodNotAllowed, b""),
            Parse::Incomplete => {}
        }
        let _ = stream.close();
    }
    let _ = listener.close();
    vfs.disconnect();
}

fn read_head(stream: &mut TcpStream<'_>) -> Vec<u8> {
    let mut head = Vec::new();
    let mut chunk = [0u8; READ_CHUNK_BYTES];
    loop {
        match stream.read_timeout(&mut chunk, HEAD_READ_TIMEOUT_MS) {
            Ok(Some(0)) | Ok(None) | Err(_) => return head,
            Ok(Some(count)) => {
                head.extend_from_slice(&chunk[..count]);
                if !matches!(parse_request_head(&head), Parse::Incomplete) {
                    return head;
                }
            }
        }
    }
}

fn respond(stream: &mut TcpStream<'_>, vfs: &Vfs, file: &str, request: &Request<'_>) {
    if request.path == b"/" {
        send(stream, Status::Ok, ROOT_BODY);
    } else if request.path == b"/file" {
        match vfs.read_whole(file) {
            Ok(body) => send(stream, Status::Ok, &body),
            Err(_) => send(stream, Status::NotFound, b""),
        }
    } else {
        send(stream, Status::NotFound, b"");
    }
}

fn send(stream: &mut TcpStream<'_>, status: Status, body: &[u8]) {
    let mut response = Vec::new();
    encode_response_head(status, body.len() as u64, &mut response);
    response.extend_from_slice(body);
    let _ = stream.write(&response);
}
