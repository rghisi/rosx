#![no_std]

extern crate alloc;

use alloc::format;
use alloc::string::String;
use net_protocol::arp::{self, ArpError, Operation, Packet};
use net_protocol::client::Ne2k;
use net_protocol::ethernet::{self, MAC_BYTES};
use net_protocol::ipv4::IPV4_BYTES;
use usrlib::help;
use usrlib::help::{Command, Spec};
use usrlib::syscall::Syscall;
use usrlib::println;

const DEFAULT_WATCH_SECONDS: u64 = 10;
const DEFAULT_RESPOND_SECONDS: u64 = 10;
const WHO_HAS_TIMEOUT_MS: u64 = 5_000;
const POLL_INTERVAL_MS: u64 = 10;

const SPEC: Spec = Spec {
    name: "arp",
    summary: "send and answer ARP queries on the Ethernet link",
    usage: &[
        "arp watch [secs]",
        "arp who-has <tip> [from <sip>]",
        "arp respond <ip> [secs]",
        "arp announce <ip>",
    ],
    commands: &[
        Command {
            name: "watch",
            usage: "[secs]",
            summary: "print every ARP packet seen for <secs> seconds",
        },
        Command {
            name: "who-has",
            usage: "<tip> [from <sip>]",
            summary: "ask which hardware address owns a tip",
        },
        Command {
            name: "respond",
            usage: "<ip> [secs]",
            summary: "answer ARP queries for <ip> for <secs> seconds",
        },
        Command {
            name: "announce",
            usage: "<ip>",
            summary: "send one gratuitous ARP announcement for <ip>",
        },
    ],
    examples: &["arp who-has 10.0.2.15", "arp announce 10.0.2.15"],
};

fn format_mac(mac: [u8; MAC_BYTES]) -> String {
    let mut rendered = String::new();
    for (index, byte) in mac.iter().enumerate() {
        if index > 0 {
            rendered.push(':');
        }
        rendered.push_str(&format!("{byte:02x}"));
    }
    rendered
}

fn format_ipv4(address: [u8; 4]) -> String {
    format!(
        "{}.{}.{}.{}",
        address[0], address[1], address[2], address[3]
    )
}

fn describe_error(error: ArpError) -> &'static str {
    match error {
        ArpError::TooShort => "too short",
        ArpError::HardwareFormat => "hardware format",
        ArpError::ProtocolFormat => "protocol format",
        ArpError::AddressSize => "address size",
    }
}

fn describe_packet(packet: &Packet) -> String {
    let sender = format!("{} ({})", format_ipv4(packet.sender_ip), format_mac(packet.sender_mac));
    let target = format!("{} ({})", format_ipv4(packet.target_ip), format_mac(packet.target_mac));
    match packet.operation {
        Operation::Request => format!(
            "arp request: who-has {} tell {}",
            format_ipv4(packet.target_ip),
            format_ipv4(packet.sender_ip)
        ),
        Operation::Reply => format!("arp reply: {} is at {}", sender, format_mac(packet.sender_mac)),
        Operation::Other(code) => format!("arp op {code}: {sender} -> {target}"),
    }
}

struct WatchTally {
    arp_frames: u32,
    malformed: u32,
    other: u32,
}

fn watch(nic: &Ne2k, seconds: u64) {
    let deadline = Syscall::now() + seconds * 1000;
    let mut tally = WatchTally { arp_frames: 0, malformed: 0, other: 0 };
    let mut first_poll = true;
    loop {
        let polled = nic.poll();
        if first_poll {
            println!("arp watch polling");
            first_poll = false;
        }
        match polled {
            Ok(Some(frame)) => match ethernet::decode(&frame) {
                Err(_) => {
                    tally.malformed += 1;
                    println!("arp runt: {} bytes", frame.len());
                }
                Ok(header) if header.ethertype != ethernet::ETHERTYPE_ARP => {
                    tally.other += 1;
                    println!(
                        "arp skip: ethertype {:04x} from {}",
                        header.ethertype,
                        format_mac(header.source)
                    );
                }
                Ok(header) => match arp::decode(header.payload) {
                    Ok(packet) => {
                        tally.arp_frames += 1;
                        println!("{}", describe_packet(&packet));
                    }
                    Err(error) => {
                        tally.malformed += 1;
                        println!(
                            "arp malformed: {} ({} bytes)",
                            describe_error(error),
                            frame.len()
                        );
                    }
                },
            },
            Ok(None) => {
                if Syscall::now() >= deadline {
                    break;
                }
                Syscall::sleep(POLL_INTERVAL_MS);
            }
            Err(_) => {
                println!("arp poll failed");
                break;
            }
        }
    }
    println!(
        "arp watch done: {} arp, {} malformed, {} other",
        tally.arp_frames, tally.malformed, tally.other
    );
}

fn announce(nic: &Ne2k, my_ip: [u8; IPV4_BYTES]) {
    let Ok(mac) = nic.mac() else {
        println!("arp mac failed");
        return;
    };
    match nic.send(&arp::gratuitous_reply(mac, my_ip)) {
        Ok(()) => println!("arp announced {} is at {}", format_ipv4(my_ip), format_mac(mac)),
        Err(_) => println!("arp send failed"),
    }
}

fn respond(nic: &Ne2k, my_ip: [u8; IPV4_BYTES], seconds: u64) {
    let Ok(mac) = nic.mac() else {
        println!("arp mac failed");
        return;
    };
    let deadline = Syscall::now() + seconds * 1000;
    let mut answers = 0u32;
    loop {
        match nic.poll() {
            Ok(Some(frame)) => {
                let request = match ethernet::decode(&frame) {
                    Ok(header) if header.ethertype == ethernet::ETHERTYPE_ARP => {
                        arp::decode(header.payload)
                            .ok()
                            .filter(|packet| is_arp_request_for(packet, my_ip))
                    }
                    _ => None,
                };
                if let Some(packet) = request {
                    let answer = arp::reply(mac, my_ip, packet.sender_mac, packet.sender_ip);
                    if nic.send(&answer).is_ok() {
                        answers += 1;
                        println!(
                            "arp replied to {} ({})",
                            format_ipv4(packet.sender_ip),
                            format_mac(packet.sender_mac)
                        );
                    }
                }
            }
            Ok(None) => {
                if Syscall::now() >= deadline {
                    println!("arp respond done: {} replies", answers);
                    return;
                }
                Syscall::sleep(POLL_INTERVAL_MS);
            }
            Err(_) => {
                println!("arp poll failed");
                return;
            }
        }
    }
}

fn is_arp_reply_from(packet: &Packet, target: [u8; IPV4_BYTES]) -> bool {
    packet.operation == Operation::Reply && packet.sender_ip == target
}

fn is_arp_request_for(packet: &Packet, target: [u8; IPV4_BYTES]) -> bool {
    packet.operation == Operation::Request && packet.target_ip == target
}

fn who_has(nic: &Ne2k, source_ip: [u8; IPV4_BYTES], target_ip: [u8; IPV4_BYTES]) {
    let Ok(mac) = nic.mac() else {
        println!("arp mac failed");
        return;
    };
    if nic.send(&arp::request(mac, source_ip, target_ip)).is_err() {
        println!("arp send failed");
        return;
    }
    println!(
        "arp who-has {} tell {}",
        format_ipv4(target_ip),
        format_ipv4(source_ip)
    );
    let deadline = Syscall::now() + WHO_HAS_TIMEOUT_MS;
    loop {
        match nic.poll() {
            Ok(Some(frame)) => {
                let answer = match ethernet::decode(&frame) {
                    Ok(header) if header.ethertype == ethernet::ETHERTYPE_ARP => arp::decode(header.payload)
                        .ok()
                        .filter(|packet| is_arp_reply_from(packet, target_ip)),
                    _ => None,
                };
                if let Some(packet) = answer {
                    println!(
                        "arp {} is at {}",
                        format_ipv4(target_ip),
                        format_mac(packet.sender_mac)
                    );
                    return;
                }
            }
            Ok(None) => {
                if Syscall::now() >= deadline {
                    println!("arp no reply from {}", format_ipv4(target_ip));
                    return;
                }
                Syscall::sleep(POLL_INTERVAL_MS);
            }
            Err(_) => {
                println!("arp poll failed");
                return;
            }
        }
    }
}

fn parse_seconds(text: &str) -> Option<u64> {
    text.parse::<u64>().ok()
}

fn parse_ipv4(text: &str) -> Option<[u8; IPV4_BYTES]> {
    let mut octets = [0u8; IPV4_BYTES];
    let mut parts = text.split('.');
    for slot in octets.iter_mut() {
        *slot = parts.next()?.parse().ok()?;
    }
    if parts.next().is_some() {
        return None;
    }
    Some(octets)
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
    let Ok(nic) = Ne2k::connect() else {
        println!("arp no service");
        return;
    };
    match requested.first().copied() {
        Some("watch") => {
            let seconds = requested
                .get(1)
                .and_then(|text| parse_seconds(text))
                .unwrap_or(DEFAULT_WATCH_SECONDS);
            watch(&nic, seconds);
        }
        Some("who-has") => {
            let Some(target_text) = requested.get(1).copied() else {
                println!("{}", help::usage_error(&SPEC));
                return;
            };
            let Some(target_ip) = parse_ipv4(target_text) else {
                println!("arp invalid address: {target_text}");
                return;
            };
            let mut source_ip = [0u8; IPV4_BYTES];
            match (requested.get(2).copied(), requested.get(3).copied()) {
                (None, _) => {}
                (Some("from"), Some(source_text)) => {
                    let Some(parsed) = parse_ipv4(source_text) else {
                        println!("arp invalid address: {source_text}");
                        return;
                    };
                    source_ip = parsed;
                }
                (Some(unexpected), _) => {
                    println!("arp unexpected argument: {unexpected}");
                    return;
                }
            }
            who_has(&nic, source_ip, target_ip);
        }
        Some("respond") => {
            let Some(ip_text) = requested.get(1).copied() else {
                println!("{}", help::usage_error(&SPEC));
                return;
            };
            let Some(my_ip) = parse_ipv4(ip_text) else {
                println!("arp invalid address: {ip_text}");
                return;
            };
            let seconds = requested
                .get(2)
                .and_then(|text| parse_seconds(text))
                .unwrap_or(DEFAULT_RESPOND_SECONDS);
            respond(&nic, my_ip, seconds);
        }
        Some("announce") => {
            let Some(ip_text) = requested.get(1).copied() else {
                println!("{}", help::usage_error(&SPEC));
                return;
            };
            let Some(my_ip) = parse_ipv4(ip_text) else {
                println!("arp invalid address: {ip_text}");
                return;
            };
            announce(&nic, my_ip);
        }
        Some(_) | None => println!("{}", help::usage_error(&SPEC)),
    }
}
