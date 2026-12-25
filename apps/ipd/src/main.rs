#![no_std]

extern crate alloc;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;
use ip_protocol::wire::{self as ip_wire, IpError, Reply as IpReply, Request as IpRequest};
use ipd::device::FrameDevice;
use ipd::stack::{Config, Event, Stack};
use ipd::subscribers::{Claimed, Subscribers};
use net_protocol::client::{NicEvent, NicLink, Ne2k};
use net_protocol::ethernet::{MAC_BYTES, MIN_FRAME_BYTES};
use net_protocol::wire::MAX_ETHERNET_BYTES;
use usrlib::help;
use usrlib::help::Spec;
use usrlib::ipc::{IpcError, KernelTransport, Peer, Request, Retry, Selector, Service, read_data};
use usrlib::println;
use usrlib::syscall::Syscall;

const SERVICE_REQUEST_TAG: u32 = 1;
const NE2K_MESSAGE_TAG: u32 = 2;
const TIMER_TAG: u32 = 3;
const IDLE_DELAY_MS: u64 = 20;
const RETRY_DELAY_MS: u64 = 200;
const LINK_ATTEMPTS: usize = 50;
const EXIT_NO_DEVICE: u32 = 1;

struct Ne2kDevice {
    link: NicLink,
    mac: [u8; MAC_BYTES],
}

impl FrameDevice for Ne2kDevice {
    fn mac(&self) -> [u8; MAC_BYTES] {
        self.mac
    }

    fn transmit(&mut self, frame: &[u8]) {
        if frame.len() > MAX_ETHERNET_BYTES {
            return;
        }
        let mut padded = frame.to_vec();
        if padded.len() < MIN_FRAME_BYTES {
            padded.resize(MIN_FRAME_BYTES, 0);
        }
        let _ = self.link.transmit(&padded);
    }
}

struct Daemon {
    stack: Stack<Ne2kDevice>,
    subscribers: Subscribers<Peer>,
}

impl Daemon {
    fn serve_request(&mut self, service: &Service, request: Request<'_, KernelTransport>) {
        let peer = request.peer();
        let reply = match IpRequest::decode(request.data()) {
            Ok(IpRequest::Neigh) => {
                self.neigh_reply(service, request);
                return;
            }
            Ok(ip_request) => self.dispatch(peer, ip_request),
            Err(error) => Some(IpReply::Err { error }),
        };
        if let Some(reply) = reply {
            if let Ok(frame) = reply.encode() {
                let _ = request.reply(&frame);
            }
        }
    }

    fn dispatch(&mut self, peer: Peer, request: IpRequest) -> Option<IpReply> {
        match request {
            IpRequest::Status => Some(IpReply::Status(self.status_snapshot())),
            IpRequest::Config {
                address,
                prefix_len,
                gateway,
            } => {
                self.stack.configure(Config {
                    address,
                    prefix_len,
                    gateway,
                });
                println!(
                    "[IPD] configured {}/{} gw {}",
                    ip_wire::format_address(address),
                    prefix_len,
                    gateway
                        .map(ip_wire::format_address)
                        .unwrap_or_else(|| "none".into())
                );
                Some(IpReply::Ack)
            }
            IpRequest::Subscribe { icmp_kind } => {
                self.subscribers.subscribe(peer, icmp_kind);
                Some(IpReply::Ack)
            }
            IpRequest::SubscribeProtocol { protocol } => {
                match self.subscribers.claim(peer, protocol) {
                    Ok(()) => Some(IpReply::Ack),
                    Err(Claimed) => Some(IpReply::Err {
                        error: IpError::Claimed,
                    }),
                }
            }
            IpRequest::SendIp {
                destination,
                protocol,
                token,
                length,
            } => {
                let payload = read_data(token)
                    .ok()
                    .filter(|payload| payload.len() == length as usize);
                match payload {
                    Some(payload) => {
                        let now_ms = Syscall::now();
                        if let Err(error) =
                            self.stack.send_ip(destination, protocol, &payload, now_ms)
                        {
                            println!(
                                "[IPD] send to {} refused: {:?}",
                                ip_wire::format_address(destination),
                                error
                            );
                        }
                    }
                    None => println!("[IPD] send payload unread"),
                }
                None
            }
            IpRequest::Neigh => None,
        }
    }

    fn status_snapshot(&mut self) -> ip_wire::Status {
        let counters = self.stack.counters();
        let configured = self.stack.config();
        ip_wire::Status {
            link: true,
            configured: configured.is_some(),
            address: configured.map(|config| config.address).unwrap_or([0; 4]),
            prefix_len: configured.map(|config| config.prefix_len).unwrap_or(0),
            gateway: configured.and_then(|config| config.gateway),
            mac: self.stack.mac(),
            counters: ip_wire::StatusCounters {
                rx_frames: counters.rx_frames,
                tx_frames: counters.tx_frames,
                rx_dropped: counters.rx_dropped,
                tx_dropped: counters.tx_dropped,
                arp_answers: counters.arp_answers,
                echo_answers: counters.echo_answers,
            },
        }
    }

    fn neigh_reply(&mut self, service: &Service, request: Request<'_, KernelTransport>) {
        let now_ms = Syscall::now();
        let neighbours = self.stack.neighbours(now_ms);
        let blob = ip_wire::encode_neighbours_table(&neighbours);
        let object = match service.attach(request.peer(), &blob) {
            Ok(object) => object,
            Err(_) => {
                let reply = IpReply::Err {
                    error: IpError::Congested,
                };
                if let Ok(frame) = reply.encode() {
                    let _ = request.reply(&frame);
                }
                return;
            }
        };
        let reply = IpReply::Neigh {
            token: object.token(),
            entries: neighbours.len() as u16,
        };
        let Ok(frame) = reply.encode() else {
            drop(object);
            return;
        };
        let _ = request.reply_holding(&frame, object);
    }

    fn handle_frame(&mut self, service: &Service, frame: &[u8]) {
        let now_ms = Syscall::now();
        let events = self.stack.on_frame(frame, now_ms);
        self.fan_out(service, events);
    }

    fn tick(&mut self, service: &Service) {
        let now_ms = Syscall::now();
        let events = self.stack.tick(now_ms);
        self.fan_out(service, events);
    }

    fn fan_out(&mut self, service: &Service, events: Vec<Event>) {
        for event in events {
            match event {
                Event::Datagram {
                    source,
                    protocol,
                    payload,
                } => self.push_datagram(service, source, protocol, &payload),
                Event::Unreachable { destination } => {
                    self.push_unreachable(destination, ip_wire::UnreachableReason::NoRoute)
                }
            }
        }
    }

    fn push_datagram(
        &mut self,
        service: &Service,
        source: [u8; 4],
        protocol: u8,
        payload: &[u8],
    ) {
        if payload.is_empty()
            || payload.len() > ip_wire::MAX_IP_PAYLOAD_BYTES
            || self.subscribers.is_empty()
        {
            return;
        }
        let icmp_kind = payload[0];
        let recipients: Vec<Peer> = self.subscribers.recipients(protocol, icmp_kind).collect();
        for peer in recipients {
            let Ok(object) = service.attach(peer, payload) else {
                continue;
            };
            let notice = IpReply::PushDatagram {
                source,
                protocol,
                token: object.token(),
                length: payload.len() as u16,
            };
            match notice.encode() {
                Err(_) => {
                    drop(object);
                }
                Ok(frame) => match service.push_holding(peer, &frame, object) {
                    Ok(()) => {}
                    Err(IpcError::Disconnected) => {
                        self.subscribers.drop_connection(peer);
                    }
                    Err(_) => {}
                },
            }
        }
    }

    fn push_unreachable(&mut self, destination: [u8; 4], reason: ip_wire::UnreachableReason) {
        let Ok(frame) = IpReply::PushUnreachable { destination, reason }.encode() else {
            return;
        };
        let recipients: Vec<Peer> = self.subscribers.every().collect();
        for peer in recipients {
            if matches!(peer.send(&frame), Err(IpcError::Disconnected)) {
                self.subscribers.drop_connection(peer);
            }
        }
    }
}

fn mac_text(mac: [u8; MAC_BYTES]) -> String {
    let mut rendered = String::new();
    for (index, byte) in mac.iter().enumerate() {
        if index > 0 {
            rendered.push(':');
        }
        rendered.push_str(&format!("{byte:02x}"));
    }
    rendered
}

const SPEC: Spec = Spec {
    name: "ipd",
    summary: "the IPv4 stack daemon, service ip/ip0; clients: ip and tcpd; started by init, do not run by hand",
    usage: &["ipd"],
    commands: &[],
    examples: &[],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    println!("[IPD] ip stack daemon");
    let Ok(service) = Service::<KernelTransport>::bind_with(
        ip_wire::SERVICE_NAME,
        "ip",
        Retry::Forever,
    ) else {
        unreachable!("Retry::Forever never answers an error");
    };
    let (link, mac) = attach_link();
    println!("[IPD] link up on NE2K mac {}", mac_text(mac));
    let mut daemon = Daemon {
        stack: Stack::new(Ne2kDevice { link, mac }),
        subscribers: Subscribers::new(),
    };
    println!("[IPD] bound {}, awaiting configuration", ip_wire::SERVICE_NAME);
    loop {
        let Ok(mut selector) = Selector::new() else {
            Syscall::sleep(IDLE_DELAY_MS);
            continue;
        };
        let mut armed = false;
        armed |= selector.add_receive(&service, SERVICE_REQUEST_TAG).is_ok();
        if let Some(deadline) = daemon.stack.next_deadline() {
            let wait = deadline.saturating_sub(Syscall::now());
            armed |= selector
                .add_timer(Duration::from_millis(wait), TIMER_TAG)
                .is_ok();
        }
        let link = daemon.stack.device_mut().link.channel();
        armed |= selector.add_receive(link, NE2K_MESSAGE_TAG).is_ok();
        if !armed {
            Syscall::sleep(IDLE_DELAY_MS);
            continue;
        }
        match selector.wait() {
            Ok(NE2K_MESSAGE_TAG) => {
                match daemon.stack.device_mut().link.next_event() {
                    Ok(NicEvent::Frame(frame)) => daemon.handle_frame(&service, &frame),
                    Ok(NicEvent::Reply) => {}
                    Err(_) => {
                        println!("[IPD] NE2K connection lost");
                        Syscall::sleep(RETRY_DELAY_MS);
                    }
                }
            }
            Ok(SERVICE_REQUEST_TAG) => {
                if let Ok(request) = service.receive() {
                    daemon.serve_request(&service, request);
                }
            }
            Ok(_) => {}
            Err(_) => Syscall::sleep(IDLE_DELAY_MS),
        }
        daemon.tick(&service);
    }
}

fn attach_link() -> (NicLink, [u8; MAC_BYTES]) {
    for _ in 0..LINK_ATTEMPTS {
        if let Ok(nic) = Ne2k::connect() {
            let mac = nic.mac().unwrap_or([0u8; MAC_BYTES]);
            if let Ok(link) = nic.watch() {
                return (link, mac);
            }
        }
        Syscall::sleep(RETRY_DELAY_MS);
    }
    println!("[IPD] no NE2K service, exiting");
    Syscall::exit(EXIT_NO_DEVICE);
}
