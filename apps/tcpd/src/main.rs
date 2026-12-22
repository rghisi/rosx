#![no_std]

extern crate alloc;

use alloc::format;
use alloc::vec;
use alloc::vec::Vec;
use ip_protocol::client::Ip;
use ip_protocol::wire::format_address;
use net_protocol::ipv4::PROTO_TCP;
use tcp_protocol::wire::{
    ErrCode, Reply as TcpReply, Request as TcpRequest, SERVICE_NAME, FRAME_BYTES,
};
use tcpd::server::{Action, Server};
use usrlib::handle::{
    UserBindingHandle, UserConnectionHandle, UserDataHandle, UserFutureHandle,
};
use usrlib::help;
use usrlib::help::Spec;
use usrlib::ipc::bind_instance;
use usrlib::println;
use usrlib::syscall::Syscall;

const SERVICE_REQUEST_TAG: u32 = 1;
const IP_MESSAGE_TAG: u32 = 2;
const TIMER_TAG: u32 = 3;
const IDLE_DELAY_MS: u64 = 20;
const RETRY_DELAY_MS: u64 = 200;
const DATA_HELD_FRAMES: usize = 32;
const INCOMING_READ_CHUNK_BYTES: usize = 4096;
const EXIT_NO_IPD: u32 = 1;
const EXIT_CLAIMED: u32 = 2;

struct Daemon {
    server: Server,
    ip: Ip,
    binding: Option<UserBindingHandle>,
    clients: Vec<(u32, UserConnectionHandle)>,
    held: Vec<(u32, UserDataHandle)>,
}

impl Daemon {
    fn await_claim(&mut self) {
        while self.binding.is_none() {
            match self.ip.receive() {
                Ok(event) => {
                    let actions = self.server.on_ip_event(event, Syscall::now());
                    self.run(actions);
                }
                Err(_) => Syscall::sleep(RETRY_DELAY_MS),
            }
        }
    }

    fn run_loop(&mut self) {
        let binding = self.binding.expect("bound before the loop");
        let mut request_future: Option<UserFutureHandle> = None;
        let mut message_future: Option<UserFutureHandle> = None;
        let mut armed: Vec<(UserFutureHandle, u64)> = Vec::new();
        loop {
            if request_future.is_none() {
                request_future = Syscall::ipc_accept_message(binding);
            }
            if message_future.is_none() {
                message_future = self.ip.receive_future().ok();
            }
            let (Some(request), Some(message)) = (request_future, message_future) else {
                Syscall::sleep(RETRY_DELAY_MS);
                continue;
            };
            let Ok(set) = Syscall::waitset_create() else {
                Syscall::sleep(IDLE_DELAY_MS);
                continue;
            };
            if Syscall::waitset_attach(set, request, SERVICE_REQUEST_TAG).is_err() {
                Syscall::waitset_drop(set);
                let _ = Syscall::future_cancel(request);
                request_future = None;
                Syscall::sleep(IDLE_DELAY_MS);
                continue;
            }
            if Syscall::waitset_attach(set, message, IP_MESSAGE_TAG).is_err() {
                let _ = Syscall::future_cancel(message);
                message_future = None;
            }
            armed.retain(|(handle, _)| {
                if Syscall::waitset_attach(set, *handle, TIMER_TAG).is_ok() {
                    true
                } else {
                    let _ = Syscall::future_cancel(*handle);
                    false
                }
            });
            match Syscall::waitset_wait(set) {
                Ok((child, IP_MESSAGE_TAG)) => {
                    message_future = None;
                    match self.ip.consume_receive(child) {
                        Ok(event) => {
                            let actions = self.server.on_ip_event(event, Syscall::now());
                            self.run(actions);
                        }
                        Err(_) => {
                            println!("[TCPD] ipd connection lost");
                            Syscall::sleep(RETRY_DELAY_MS);
                        }
                    }
                }
                Ok((child, SERVICE_REQUEST_TAG)) => {
                    request_future = None;
                    self.serve_accepted(child);
                }
                Ok((child, TIMER_TAG)) => {
                    Syscall::wait_future(child);
                    armed.retain(|(handle, _)| *handle != child);
                    let actions = self.server.on_timer(Syscall::now());
                    self.run(actions);
                    let _ = self.ip.request_status();
                }
                Ok(_) => {}
                Err(_) => {
                    Syscall::sleep(IDLE_DELAY_MS);
                }
            }
            Syscall::waitset_drop(set);
            self.pump_output();
            if let Some(deadline) = self.server.next_deadline() {
                if !armed.iter().any(|(_, armed_deadline)| *armed_deadline <= deadline) {
                    let wait = deadline.saturating_sub(Syscall::now());
                    if let Some(handle) = Syscall::timer_start(wait) {
                        armed.push((handle, deadline));
                    }
                }
            }
        }
    }

    fn run(&mut self, actions: Vec<Action>) {
        self.pump_output();
        for action in actions {
            match action {
                Action::Bind => {
                    self.binding = Some(bind_with_retry());
                    println!("[TCPD] bound TCP");
                    let _ = self.ip.request_status();
                }
                Action::Exit => {
                    println!("[TCPD] protocol 6 is claimed by another service");
                    Syscall::exit(EXIT_CLAIMED);
                }
                Action::AskStatus => {
                    let _ = self.ip.request_status();
                }
                Action::Reply { owner, reply } => self.send_reply(owner, reply),
                Action::Data {
                    owner,
                    conn,
                    payload,
                } => self.send_data(owner, conn, payload),
            }
        }
    }

    fn serve_accepted(&mut self, child: UserFutureHandle) {
        let Some((connection, frame)) = accepted_request(child) else {
            return;
        };
        let owner = conn_owner(connection);
        self.release_held(owner);
        self.remember(owner, connection);
        let actions = match TcpRequest::decode(&frame) {
            Ok(request) => self.dispatch(owner, request),
            Err(_) => vec![Action::Reply {
                owner,
                reply: TcpReply::Err {
                    code: ErrCode::Protocol,
                    conn: 0,
                },
            }],
        };
        self.run(actions);
        self.pump_output();
    }

    fn dispatch(&mut self, owner: u32, request: TcpRequest) -> Vec<Action> {
        let now_ms = Syscall::now();
        match request {
            TcpRequest::Connect { address, port } => {
                self.server.on_connect(owner, address, port, now_ms)
            }
            TcpRequest::Send { conn, token, length } => {
                match drain_incoming(token).filter(|payload| payload.len() == length as usize) {
                    Some(payload) => self.server.on_send(owner, conn, payload, now_ms),
                    None => vec![Action::Reply {
                        owner,
                        reply: TcpReply::Err {
                            code: ErrCode::Protocol,
                            conn,
                        },
                    }],
                }
            }
            TcpRequest::Recv { conn, max } => self.server.on_recv(owner, conn, max, now_ms),
            TcpRequest::Close { conn } => self.server.on_close(owner, conn, now_ms),
            TcpRequest::Abort { conn } => self.server.on_abort(owner, conn, now_ms),
        }
    }

    fn send_reply(&mut self, owner: u32, reply: TcpReply) {
        let Some(connection) = self.client_connection(owner) else {
            return;
        };
        let Ok(frame) = reply.encode() else {
            return;
        };
        if Syscall::ipc_send(connection, &frame).is_err() {
            self.forget_owner(owner);
        }
    }

    fn send_data(&mut self, owner: u32, conn: u32, payload: Vec<u8>) {
        let Some(connection) = self.client_connection(owner) else {
            return;
        };
        let Ok(mut object) = Syscall::ipc_data_write(connection, &payload) else {
            return;
        };
        let token = data_token(&object);
        let reply = TcpReply::Data {
            conn,
            token,
            length: payload.len() as u16,
        };
        match reply.encode() {
            Err(_) => {
                let _ = object.release();
            }
            Ok(frame) => match Syscall::ipc_send(connection, &frame) {
                Ok(()) => self.hold(owner, object),
                Err(_) => {
                    let _ = object.release();
                    self.forget_owner(owner);
                }
            },
        }
    }

    fn pump_output(&mut self) {
        for (destination, bytes) in self.server.output() {
            if let Err(error) = self.ip.send_ip(destination, PROTO_TCP, &bytes) {
                println!(
                    "[TCPD] segment to {} not sent: {:?}",
                    format_address(destination),
                    error
                );
            }
        }
    }

    fn client_connection(&self, owner: u32) -> Option<UserConnectionHandle> {
        self.clients
            .iter()
            .find(|(client, _)| *client == owner)
            .map(|(_, connection)| *connection)
    }

    fn remember(&mut self, owner: u32, connection: UserConnectionHandle) {
        match self.clients.iter().position(|(client, _)| *client == owner) {
            Some(index) => self.clients[index].1 = connection,
            None => self.clients.push((owner, connection)),
        }
    }

    fn forget_owner(&mut self, owner: u32) {
        self.server.fail_owner(owner);
        self.clients.retain(|(client, _)| *client != owner);
        self.release_held(owner);
    }

    fn hold(&mut self, owner: u32, object: UserDataHandle) {
        if self
            .held
            .iter()
            .filter(|(held_owner, _)| *held_owner == owner)
            .count()
            == DATA_HELD_FRAMES
        {
            if let Some(index) = self
                .held
                .iter()
                .position(|(held_owner, _)| *held_owner == owner)
            {
                let (_, mut stale) = self.held.remove(index);
                let _ = stale.release();
            }
        }
        self.held.push((owner, object));
    }

    fn release_held(&mut self, owner: u32) {
        self.held.retain_mut(|(held_owner, object)| {
            if *held_owner == owner {
                let _ = object.release();
                false
            } else {
                true
            }
        });
    }
}

const SPEC: Spec = Spec {
    name: "tcpd",
    summary: "the TCP daemon, service tcp/tcp0; client: tcp; started by init, do not run by hand",
    usage: &["tcpd"],
    commands: &[],
    examples: &[],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    println!("[TCPD] tcp daemon");
    let ip = match Ip::connect() {
        Ok(ip) => ip,
        Err(_) => {
            println!("[TCPD] no ipd service, exiting");
            Syscall::exit(EXIT_NO_IPD);
        }
    };
    let mut daemon = Daemon {
        server: Server::new(Syscall::now(), [0u8; 6]),
        ip,
        binding: None,
        clients: Vec::new(),
        held: Vec::new(),
    };
    if let Err(error) = daemon.ip.request_claim(PROTO_TCP) {
        println!("[TCPD] claim not sent: {:?}", error);
        Syscall::exit(EXIT_NO_IPD);
    }
    daemon.await_claim();
    daemon.run_loop();
}

fn conn_owner(connection: UserConnectionHandle) -> u32 {
    connection.value() as u32
}

fn data_token(handle: &UserDataHandle) -> u32 {
    u32::from_str_radix(&format!("{}", handle), 16).expect("canonical data token")
}

fn drain_incoming(token: u32) -> Option<Vec<u8>> {
    let mut payload = Vec::new();
    loop {
        let mut chunk = [0u8; INCOMING_READ_CHUNK_BYTES];
        let copied = Syscall::ipc_data_read(token as usize, &mut chunk).ok()?;
        if copied == 0 {
            return Some(payload);
        }
        payload.extend_from_slice(&chunk[..copied]);
    }
}

fn bind_with_retry() -> UserBindingHandle {
    loop {
        if let Ok(binding) = bind_instance(SERVICE_NAME, "tcp", Syscall::ipc_bind) {
            return binding;
        }
        Syscall::sleep(RETRY_DELAY_MS);
    }
}

fn accepted_request(
    child: UserFutureHandle,
) -> Option<(UserConnectionHandle, [u8; FRAME_BYTES])> {
    let received = Syscall::wait_for_message(child).ok()?;
    let connection = received.connection()?;
    Some((connection, *received.data()))
}
