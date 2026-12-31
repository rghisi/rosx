#![no_std]

extern crate alloc;

use alloc::vec::Vec;
use core::time::Duration;
use http_protocol::{Parse, Status, encode_response_head, parse_request_head};
use tcp_protocol::event_client::{Event, EventListener};
use usrlib::help;
use usrlib::help::Spec;
use usrlib::println;
use usrlib::syscall::Syscall;
use vfs_protocol::client::Vfs;

const ROOT_BODY: &[u8] = b"hello from httpd\n";
const HEAD_TIMEOUT_MS: u64 = 5_000;
const WRITE_TIMEOUT_MS: u64 = 30_000;
const IDLE_WAIT_MS: u64 = 1_000;

const SPEC: Spec = Spec {
    name: "evhttpd",
    summary: "serve HTTP from one event loop with many connections: / answers a fixed body, /file answers the named file",
    usage: &["evhttpd <port> <file>"],
    commands: &[],
    examples: &["evhttpd 8080 /bin/cat"],
};

#[derive(Copy, Clone, PartialEq, Eq)]
enum Phase {
    ReadingHead,
    Writing,
}

struct Connection {
    id: u32,
    phase: Phase,
    head: Vec<u8>,
    response: Vec<u8>,
    head_deadline: u64,
    write_deadline: u64,
    last_write_progress: Option<u64>,
}

impl Connection {
    fn new(id: u32, now_ms: u64) -> Self {
        Self {
            id,
            phase: Phase::ReadingHead,
            head: Vec::new(),
            response: Vec::new(),
            head_deadline: now_ms.saturating_add(HEAD_TIMEOUT_MS),
            write_deadline: 0,
            last_write_progress: None,
        }
    }

    fn deadline(&self) -> u64 {
        match self.phase {
            Phase::ReadingHead => self.head_deadline,
            Phase::Writing => self.write_deadline,
        }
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
            println!("evhttpd no filesystem service: {error:?}");
            return;
        }
    };
    let mut listener = match EventListener::bind(port) {
        Ok(listener) => listener,
        Err(error) => {
            println!("evhttpd failed to listen: {error:?}");
            vfs.disconnect();
            return;
        }
    };
    println!("evhttpd listening on {port}");
    let mut connections: Vec<Connection> = Vec::new();
    loop {
        refresh_write_deadlines(&listener, &mut connections);
        expire_connections(&mut listener, &mut connections);
        let timeout = wait_timeout(&connections);
        match listener.wait(timeout) {
            Ok(Some(event)) => {
                if !handle_event(&mut listener, &mut connections, &vfs, file, event) {
                    break;
                }
            }
            Ok(None) => {}
            Err(_) => break,
        }
    }
    vfs.disconnect();
}

fn wait_timeout(connections: &[Connection]) -> Duration {
    let now = Syscall::now();
    let wait_ms = connections
        .iter()
        .map(Connection::deadline)
        .min()
        .map_or(IDLE_WAIT_MS, |deadline| {
            deadline.saturating_sub(now).min(IDLE_WAIT_MS)
        })
        .max(1);
    Duration::from_millis(wait_ms)
}

fn refresh_write_deadlines(listener: &EventListener, connections: &mut [Connection]) {
    for connection in connections
        .iter_mut()
        .filter(|connection| connection.phase == Phase::Writing)
    {
        if let Some(progress) = listener.write_progress(connection.id) {
            if connection
                .last_write_progress
                .is_none_or(|last| progress > last)
            {
                connection.last_write_progress = Some(progress);
                connection.write_deadline = progress.saturating_add(WRITE_TIMEOUT_MS);
            }
        }
    }
}

fn expire_connections(listener: &mut EventListener, connections: &mut Vec<Connection>) {
    let now = Syscall::now();
    let expired: Vec<u32> = connections
        .iter()
        .filter(|connection| connection.deadline() <= now)
        .map(|connection| connection.id)
        .collect();
    for id in expired {
        drop_connection(listener, connections, id, true);
    }
}

fn handle_event(
    listener: &mut EventListener,
    connections: &mut Vec<Connection>,
    vfs: &Vfs,
    file: &str,
    event: Event,
) -> bool {
    match event {
        Event::Accepted { conn } => {
            if !connections.iter().any(|connection| connection.id == conn) {
                connections.push(Connection::new(conn, Syscall::now()));
            }
        }
        Event::Data { conn, bytes } => {
            let Some(index) = connections
                .iter()
                .position(|connection| connection.id == conn)
            else {
                return true;
            };
            if bytes.is_empty() {
                drop_connection(listener, connections, conn, true);
                return true;
            }
            if connections[index].phase != Phase::ReadingHead {
                return true;
            }
            connections[index].head.extend_from_slice(&bytes);
            if matches!(
                parse_request_head(&connections[index].head),
                Parse::Incomplete
            ) {
                if listener.recv(conn).is_err() {
                    drop_connection(listener, connections, conn, true);
                }
            } else {
                let response = make_response(vfs, file, &connections[index].head);
                connections[index].response = response;
                connections[index].phase = Phase::Writing;
                connections[index].write_deadline = Syscall::now().saturating_add(WRITE_TIMEOUT_MS);
                connections[index].last_write_progress = None;
                let response = connections[index].response.clone();
                if listener.send(conn, &response).is_err() {
                    drop_connection(listener, connections, conn, true);
                }
            }
        }
        Event::Written { conn } => {
            if connections
                .iter()
                .any(|connection| connection.id == conn && connection.phase == Phase::Writing)
            {
                drop_connection(listener, connections, conn, false);
            }
        }
        Event::Failed { conn, .. } => {
            if conn == 0 {
                return false;
            }
            if connections.iter().any(|connection| connection.id == conn) {
                drop_connection(listener, connections, conn, true);
            }
        }
    }
    true
}

fn make_response(vfs: &Vfs, file: &str, head: &[u8]) -> Vec<u8> {
    let (status, body) = match parse_request_head(head) {
        Parse::Request(request) if request.path == b"/" => (Status::Ok, ROOT_BODY.to_vec()),
        Parse::Request(request) if request.path == b"/file" => match vfs.read_whole(file) {
            Ok(body) => (Status::Ok, body),
            Err(_) => (Status::NotFound, Vec::new()),
        },
        Parse::Request(_) => (Status::NotFound, Vec::new()),
        Parse::BadRequest => (Status::BadRequest, Vec::new()),
        Parse::MethodNotAllowed => (Status::MethodNotAllowed, Vec::new()),
        Parse::Incomplete => (Status::BadRequest, Vec::new()),
    };
    let mut response = Vec::new();
    encode_response_head(status, body.len() as u64, &mut response);
    response.extend_from_slice(&body);
    response
}

fn drop_connection(
    listener: &mut EventListener,
    connections: &mut Vec<Connection>,
    id: u32,
    abort: bool,
) {
    if abort {
        let _ = listener.abort(id);
    } else {
        let _ = listener.close(id);
    }
    connections.retain(|connection| connection.id != id);
}
