#![no_std]

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;
use ip_protocol::client::{Ip, IpStream};
use ip_protocol::wire::format_address;
use net_protocol::ipv4::PROTO_TCP;
use tcp_protocol::wire::{
    ErrCode, Reply as TcpReply, Request as TcpRequest, SERVICE_NAME, FRAME_BYTES,
};
use tcpd::server::{Action, Server};
use usrlib::help;
use usrlib::help::Spec;
use usrlib::ipc::{KernelTransport, Peer, Retry, Selector, Service, read_data};
use usrlib::println;
use usrlib::syscall::Syscall;
use core::time::Duration;

const SERVICE_REQUEST_TAG: u32 = 1;
const IP_MESSAGE_TAG: u32 = 2;
const TIMER_TAG: u32 = 3;
const IDLE_DELAY_MS: u64 = 20;
const RETRY_DELAY_MS: u64 = 200;
const EXIT_NO_IPD: u32 = 1;
const EXIT_CLAIMED: u32 = 2;

struct Daemon {
    server: Server,
    ip: IpStream,
    service: Option<Service<KernelTransport>>,
    clients: Vec<(u32, Peer<KernelTransport>)>,
}

impl Daemon {
    fn await_claim(&mut self) {
        while self.service.is_none() {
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
        loop {
            let Ok(mut selector) = Selector::new() else {
                Syscall::sleep(IDLE_DELAY_MS);
                continue;
            };
            let mut attached = false;
            if let Some(service) = self.service.as_ref() {
                attached |= selector.add_receive(service, SERVICE_REQUEST_TAG).is_ok();
            }
            attached |= selector
                .add_receive(self.ip.channel(), IP_MESSAGE_TAG)
                .is_ok();
            if let Some(deadline) = self.server.next_deadline() {
                let wait = deadline.saturating_sub(Syscall::now());
                attached |= selector
                    .add_timer(Duration::from_millis(wait), TIMER_TAG)
                    .is_ok();
            }
            if !attached {
                Syscall::sleep(RETRY_DELAY_MS);
                continue;
            }
            match selector.wait() {
                Ok(IP_MESSAGE_TAG) => {
                    match self.ip.receive() {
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
                Ok(SERVICE_REQUEST_TAG) => {
                    let incoming = self
                        .service
                        .as_ref()
                        .and_then(|service| service.receive().ok())
                        .map(|request| (request.peer(), *request.data()));
                    if let Some((peer, frame)) = incoming {
                        self.serve_peer(peer, frame);
                    }
                }
                Ok(TIMER_TAG) => {
                    let actions = self.server.on_timer(Syscall::now());
                    self.run(actions);
                    let _ = self.ip.request_status();
                }
                Ok(_) => {}
                Err(_) => {
                    Syscall::sleep(IDLE_DELAY_MS);
                }
            }
            self.pump_output();
        }
    }

    fn run(&mut self, actions: Vec<Action>) {
        self.pump_output();
        for action in actions {
            match action {
                Action::Bind => {
                    if let Ok(service) = Service::<KernelTransport>::bind_with(
                        SERVICE_NAME,
                        "tcp",
                        Retry::Forever,
                    ) {
                        self.service = Some(service);
                    }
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

    fn serve_peer(&mut self, peer: Peer<KernelTransport>, frame: [u8; FRAME_BYTES]) {
        let owner = peer.id();
        self.remember(owner, peer);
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
                match read_data(token)
                    .ok()
                    .filter(|payload| payload.len() == length as usize)
                {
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
            TcpRequest::Listen { port } => self.server.on_listen(owner, port, now_ms),
            TcpRequest::Accept { listener } => self.server.on_accept(owner, listener, now_ms),
            TcpRequest::Share { conn } => self.server.on_share(owner, conn, now_ms),
            TcpRequest::Adopt { conn, ticket } => {
                self.server.on_adopt(owner, conn, ticket, now_ms)
            }
        }
    }

    fn send_reply(&mut self, owner: u32, reply: TcpReply) {
        let Some(peer) = self.client_peer(owner) else {
            return;
        };
        let Ok(frame) = reply.encode() else {
            return;
        };
        if peer.send(&frame).is_err() {
            self.forget_owner(owner);
        }
    }

    fn send_data(&mut self, owner: u32, conn: u32, payload: Vec<u8>) {
        let Some(peer) = self.client_peer(owner) else {
            return;
        };
        let pushed = match self.service.as_ref() {
            Some(service) => match service.attach(peer, &payload) {
                Ok(object) => {
                    let token = object.token();
                    let reply = TcpReply::Data {
                        conn,
                        token,
                        length: payload.len() as u16,
                    };
                    match reply.encode() {
                        Err(_) => {
                            drop(object);
                            return;
                        }
                        Ok(frame) => service.push_holding(peer, &frame, object),
                    }
                }
                Err(_) => return,
            },
            None => return,
        };
        if pushed.is_err() {
            self.forget_owner(owner);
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

    fn client_peer(&self, owner: u32) -> Option<Peer<KernelTransport>> {
        self.clients
            .iter()
            .find(|(client, _)| *client == owner)
            .map(|(_, peer)| *peer)
    }

    fn remember(&mut self, owner: u32, peer: Peer<KernelTransport>) {
        match self.clients.iter().position(|(client, _)| *client == owner) {
            Some(index) => self.clients[index].1 = peer,
            None => self.clients.push((owner, peer)),
        }
    }

    fn forget_owner(&mut self, owner: u32) {
        self.server.fail_owner(owner);
        if let (Some(service), Some(peer)) = (self.service.as_ref(), self.client_peer(owner)) {
            service.release_held(peer);
        }
        self.clients.retain(|(client, _)| *client != owner);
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
    let stream = match ip.claim(PROTO_TCP) {
        Ok(stream) => stream,
        Err(error) => {
            println!("[TCPD] claim not sent: {error:?}");
            Syscall::exit(EXIT_NO_IPD);
        }
    };
    let mut daemon = Daemon {
        server: Server::new(Syscall::now(), [0u8; 6]),
        ip: stream,
        service: None,
        clients: Vec::new(),
    };
    daemon.await_claim();
    daemon.run_loop();
}
