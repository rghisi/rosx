#![no_std]

extern crate alloc;

use alloc::boxed::Box;
use block_protocol::manager::wire::{self, Reply, Request};
use block_protocol::wire::BlockError;
use blockd::namespace::DeviceTable;
use blockd::provider::{AtaProvider, Provider, ATA_SERVICE};
use usrlib::help;
use usrlib::help::Spec;
use usrlib::ipc::{Service, read_data};
use usrlib::println;
use usrlib::syscall::Syscall;

const REBIND_DELAY_MS: u64 = 100;

fn open_provider(service: &str) -> Result<Box<dyn Provider>, BlockError> {
    if blockd::namespace::provider_source(service).is_none() {
        return Err(BlockError::Unsupported);
    }
    AtaProvider::dial(ATA_SERVICE).map(|provider| Box::new(provider) as Box<dyn Provider>)
}

const SPEC: Spec = Spec {
    name: "blockd",
    summary: "the block device manager, service block/blockd0; clients: attach; started by init, do not run by hand",
    usage: &["blockd"],
    commands: &[],
    examples: &[],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    println!("[BLOCKD] block device manager");
    let mut table = DeviceTable::new();
    loop {
        match Service::bind(wire::SERVICE_NAME, "blockd") {
            Ok(service) => {
                println!("[BLOCKD] ready");
                serve(&mut table, &service);
            }
            Err(_) => Syscall::sleep(REBIND_DELAY_MS),
        }
    }
}

fn serve(table: &mut DeviceTable, service: &Service) {
    service.serve(|request| serve_one(table, service, request));
}

fn serve_one(table: &mut DeviceTable, service: &Service, request: usrlib::ipc::Request<'_>) {
    let frame = *request.data();
    match Request::decode(&frame) {
        Ok(wire_request) => dispatch(table, service, request, wire_request),
        Err(error) => {
            let _ = request.reply(&encode_reply(&Reply::Err(error)));
        }
    }
}

fn dispatch(
    table: &mut DeviceTable,
    service: &Service,
    request: usrlib::ipc::Request<'_>,
    wire: Request<'_>,
) {
    match wire {
        Request::Register { service: name } => {
            let frame = register(table, name);
            let _ = request.reply(&frame);
        }
        Request::List => match wire::encode_device_list(&table.list()) {
            Err(error) => {
                let _ = request.reply(&encode_reply(&Reply::Err(error)));
            }
            Ok(blob) => payload_reply(service, request, &blob),
        },
        Request::Probe { name } => match table.probe(name) {
            Err(error) => {
                let _ = request.reply(&encode_reply(&Reply::Err(error)));
            }
            Ok(device) => {
                let _ = request.reply(&encode_reply(&Reply::Probe {
                    block_count: device.block_count,
                    block_size: device.block_size,
                    kind: device.kind,
                    state: device.state,
                    description: &device.description,
                }));
            }
        },
        Request::Read { name, block, count } => match table.read(name, block, count) {
            Err(error) => {
                let _ = request.reply(&encode_reply(&Reply::Err(error)));
            }
            Ok(payload) => payload_reply(service, request, &payload),
        },
        Request::Write {
            name,
            block,
            count,
            token,
        } => match read_data(token) {
            Err(_) => {
                let _ = request.reply(&encode_reply(&Reply::Err(BlockError::Protocol)));
            }
            Ok(payload) => match table.write(name, block, count, &payload) {
                Err(error) => {
                    let _ = request.reply(&encode_reply(&Reply::Err(error)));
                }
                Ok(()) => {
                    let _ = request.reply(&encode_reply(&Reply::Ack));
                }
            },
        },
        Request::Flush { name } => match table.flush(name) {
            Err(error) => {
                let _ = request.reply(&encode_reply(&Reply::Err(error)));
            }
            Ok(()) => {
                let _ = request.reply(&encode_reply(&Reply::Ack));
            }
        },
    }
}

fn register(table: &mut DeviceTable, service: &str) -> [u8; wire::FRAME_BYTES] {
    let provider = match open_provider(service) {
        Err(error) => return encode_reply(&Reply::Err(error)),
        Ok(provider) => provider,
    };
    match table.register(service, provider) {
        Err(error) => encode_reply(&Reply::Err(error)),
        Ok(verdicts) => {
            for verdict in verdicts {
                println!("[BLOCKD] {verdict}");
            }
            encode_reply(&Reply::Ack)
        }
    }
}

fn payload_reply(service: &Service, request: usrlib::ipc::Request<'_>, payload: &[u8]) {
    match service.attach(request.peer(), payload) {
        Err(_) => {
            let _ = request.reply(&encode_reply(&Reply::Err(BlockError::Busy)));
        }
        Ok(object) => {
            let frame = encode_reply(&Reply::Data { token: object.token() });
            let _ = request.reply_holding(&frame, object);
        }
    }
}

fn encode_reply(reply: &Reply<'_>) -> [u8; wire::FRAME_BYTES] {
    reply.encode().unwrap_or_else(|_| protocol_error())
}

fn protocol_error() -> [u8; wire::FRAME_BYTES] {
    Reply::Err(BlockError::Protocol)
        .encode()
        .expect("protocol error reply always encodes")
}
