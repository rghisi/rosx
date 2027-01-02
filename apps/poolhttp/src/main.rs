#![no_std]

extern crate alloc;

use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use http_protocol::{Parse, Request, Status, encode_response_head, parse_request_head};
use poolhttp::{Handoff, HandoffQueue, share_should_continue};
use tcp_protocol::client::{Tcp, TcpClientError, TcpListener, TcpStream};
use usrlib::handle::UserFutureHandle;
use usrlib::help;
use usrlib::help::Spec;
use usrlib::println;
use usrlib::sync::{Condvar, Mutex};
use usrlib::syscall::Syscall;
use vfs_protocol::client::Vfs;

const ROOT_BODY: &[u8] = b"hello from httpd\n";
const HEAD_TIMEOUT_MS: u64 = 5_000;
const WRITE_TIMEOUT_MS: u64 = 30_000;
const READ_CHUNK_BYTES: usize = 1024;
const DEFAULT_WORKERS: usize = 8;
const MAX_WORKERS: usize = 24;

const SPEC: Spec = Spec {
    name: "poolhttp",
    summary: "serve HTTP from a fixed pool of worker threads, each with its own channel",
    usage: &["poolhttp <port> <file> [workers]"],
    commands: &[],
    examples: &["poolhttp 8080 /bin/cat", "poolhttp 8080 /bin/cat 2"],
};

static HANDOFFS: Mutex<HandoffQueue> = Mutex::new(HandoffQueue::new());
static HANDOFF_READY: Condvar = Condvar::new();
static STOP: AtomicBool = AtomicBool::new(false);
static FILE: Mutex<&'static str> = Mutex::new("");
static WORKER_READY: AtomicUsize = AtomicUsize::new(0);
static WORKER_FAILED: AtomicUsize = AtomicUsize::new(0);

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
    if requested.len() < 2 || requested.len() > 3 {
        println!("{}", help::usage_error(&SPEC));
        return;
    }
    let Ok(port) = requested[0].parse::<u16>() else {
        println!("{}", help::usage_error(&SPEC));
        return;
    };
    let workers = if requested.len() == 3 {
        requested[2].parse::<usize>().ok()
    } else {
        Some(DEFAULT_WORKERS)
    };
    let Some(workers) = workers.filter(|count| (1..=MAX_WORKERS).contains(count)) else {
        println!("{}", help::usage_error(&SPEC));
        return;
    };
    if port == 0 {
        println!("{}", help::usage_error(&SPEC));
        return;
    }
    serve(port, requested[1], workers);
}

fn serve(port: u16, file: &'static str, workers: usize) {
    let mut listener = match TcpListener::bind(port) {
        Ok(listener) => listener,
        Err(error) => {
            println!("poolhttp failed to listen: {error:?}");
            return;
        }
    };
    *FILE.lock() = file;
    STOP.store(false, Ordering::SeqCst);
    WORKER_READY.store(0, Ordering::SeqCst);
    WORKER_FAILED.store(0, Ordering::SeqCst);
    let mut handles = Vec::new();
    for _ in 0..workers {
        match Syscall::spawn(worker as *const () as usize) {
            Some(handle) => handles.push(handle),
            None => break,
        }
    }
    if handles.len() != workers || !wait_for_workers(handles.len()) {
        shutdown(&mut listener, handles);
        return;
    }
    println!("poolhttp listening on {port}");
    loop {
        let (stream, _, _) = match listener.accept() {
            Ok(accepted) => accepted,
            Err(error) => {
                println!("poolhttp accept failed: {error:?}");
                break;
            }
        };
        match stream.share() {
            Ok((conn, ticket)) => enqueue(Handoff { conn, ticket }),
            Err(error) => {
                if share_should_continue(&error) {
                    continue;
                }
                println!("poolhttp share channel failed: {error:?}");
                break;
            }
        }
    }
    shutdown(&mut listener, handles);
}

fn wait_for_workers(count: usize) -> bool {
    while WORKER_READY.load(Ordering::SeqCst) + WORKER_FAILED.load(Ordering::SeqCst) < count {
        if WORKER_FAILED.load(Ordering::SeqCst) != 0 {
            return false;
        }
        Syscall::task_yield();
    }
    WORKER_FAILED.load(Ordering::SeqCst) == 0
}

fn shutdown(listener: &mut TcpListener, handles: Vec<UserFutureHandle>) {
    {
        let _queue = HANDOFFS.lock();
        STOP.store(true, Ordering::SeqCst);
    }
    HANDOFF_READY.notify_all();
    for handle in handles {
        Syscall::wait_future(handle);
    }
    let _ = listener.close();
}

fn enqueue(handoff: Handoff) {
    HANDOFFS.lock().push(handoff);
    HANDOFF_READY.notify_one();
}

fn next_handoff() -> Option<Handoff> {
    let mut queue = HANDOFFS.lock();
    loop {
        if STOP.load(Ordering::SeqCst) {
            return None;
        }
        if let Some(handoff) = queue.pop() {
            return Some(handoff);
        }
        queue = HANDOFF_READY.wait(queue);
    }
}

fn worker() {
    let tcp = match Tcp::connect_service() {
        Ok(tcp) => tcp,
        Err(_) => {
            WORKER_FAILED.fetch_add(1, Ordering::SeqCst);
            return;
        }
    };
    let vfs = match Vfs::connect() {
        Ok(vfs) => vfs,
        Err(_) => {
            WORKER_FAILED.fetch_add(1, Ordering::SeqCst);
            return;
        }
    };
    let file = *FILE.lock();
    WORKER_READY.fetch_add(1, Ordering::SeqCst);
    while let Some(handoff) = next_handoff() {
        let Ok(mut stream) = tcp.adopt(handoff.conn, handoff.ticket) else {
            continue;
        };
        serve_connection(&mut stream, &vfs, file);
    }
    vfs.disconnect();
}

fn serve_connection(stream: &mut TcpStream<'_>, vfs: &Vfs, file: &str) {
    let Some(head) = read_head(stream) else {
        let _ = stream.abort();
        return;
    };
    let result = match parse_request_head(&head) {
        Parse::Request(request) => respond(stream, vfs, file, &request),
        Parse::BadRequest => send(stream, Status::BadRequest, b""),
        Parse::MethodNotAllowed => send(stream, Status::MethodNotAllowed, b""),
        Parse::Incomplete => Ok(()),
    };
    match result {
        Ok(()) => {
            let _ = stream.close();
        }
        Err(_) => {
            let _ = stream.abort();
        }
    }
}

fn read_head(stream: &mut TcpStream<'_>) -> Option<Vec<u8>> {
    let deadline = Syscall::now().saturating_add(HEAD_TIMEOUT_MS);
    let mut head = Vec::new();
    let mut chunk = [0u8; READ_CHUNK_BYTES];
    loop {
        if !matches!(parse_request_head(&head), Parse::Incomplete) {
            return Some(head);
        }
        let now = Syscall::now();
        if now >= deadline {
            return None;
        }
        match stream.read_timeout(&mut chunk, deadline - now) {
            Ok(Some(0)) => return Some(head),
            Ok(Some(count)) => head.extend_from_slice(&chunk[..count]),
            Ok(None) | Err(_) => return None,
        }
    }
}

fn respond(
    stream: &mut TcpStream<'_>,
    vfs: &Vfs,
    file: &str,
    request: &Request<'_>,
) -> Result<(), TcpClientError> {
    if request.path == b"/" {
        send(stream, Status::Ok, ROOT_BODY)
    } else if request.path == b"/file" {
        match vfs.read_whole(file) {
            Ok(body) => send(stream, Status::Ok, &body),
            Err(_) => send(stream, Status::NotFound, b""),
        }
    } else {
        send(stream, Status::NotFound, b"")
    }
}

fn send(stream: &mut TcpStream<'_>, status: Status, body: &[u8]) -> Result<(), TcpClientError> {
    let mut response = Vec::new();
    encode_response_head(status, body.len() as u64, &mut response);
    response.extend_from_slice(body);
    match stream.write_timeout(&response, WRITE_TIMEOUT_MS)? {
        Some(_) => Ok(()),
        None => Err(TcpClientError::Timeout),
    }
}
