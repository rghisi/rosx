#![no_std]

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;
use system::ipc::{MESSAGE_PAYLOAD_BYTES, encode_data_token};
use usrlib::error::DataError;
use usrlib::help;
use usrlib::help::Spec;
use usrlib::ipc::{Connection, DataObject, IpcError, KernelTransport, Retry};
use usrlib::println;

const MAX_DATA_BYTES: usize = 64 * 1024;
const OBJECT_LENGTHS: [usize; 3] = [32768, 32768, 8192];
const TOTAL_BYTES: usize = 73728;

const SPEC: Spec = Spec {
    name: "bulk",
    summary: "exercise the IPC data-object path against the bulk echo service",
    usage: &["bulk"],
    commands: &[],
    examples: &["bulk"],
};

fn payload_for(object_index: usize, length: usize) -> Vec<u8> {
    (0..length).map(|byte_index| (byte_index * 7 + object_index) as u8).collect()
}

fn probe_oversized_write(connection: &Connection) {
    let payload = vec![0u8; MAX_DATA_BYTES + 1];
    match connection.attach(&payload) {
        Err(IpcError::Data(DataError::TooLarge)) => println!("BULK TooLarge rejected"),
        _ => println!("BULK Mismatch toolarge"),
    }
}

fn probe_budget(connection: &Connection) {
    let chunk = vec![1u8; MAX_DATA_BYTES];
    let mut held: Vec<DataObject<'_>> = Vec::new();
    loop {
        match connection.attach(&chunk) {
            Ok(object) => held.push(object),
            Err(IpcError::Data(DataError::BudgetExceeded)) => {
                println!("BULK Budget rejected");
                drop(held);
                break;
            }
            Err(_) => {
                println!("BULK Mismatch budget");
                return;
            }
        }
    }
    match connection.attach(&chunk) {
        Ok(_object) => println!("BULK Refund ok"),
        Err(_) => println!("BULK Mismatch refund"),
    }
}

fn verification_round(connection: &Connection) {
    let mut handles: Vec<DataObject<'_>> = Vec::new();
    let mut echoed_total = 0usize;
    let mut verified = true;
    for (object_index, length) in OBJECT_LENGTHS.iter().enumerate() {
        let payload = payload_for(object_index, *length);
        let Ok(object) = connection.attach(&payload) else {
            verified = false;
            break;
        };
        let mut frame = [0u8; MESSAGE_PAYLOAD_BYTES];
        encode_data_token(&mut frame, object.token());
        handles.push(object);
        match connection.call(&frame) {
            Ok(reply) => {
                let mut bytes = [0u8; core::mem::size_of::<usize>()];
                bytes.copy_from_slice(&reply.data()[..core::mem::size_of::<usize>()]);
                let echoed = usize::from_ne_bytes(bytes);
                if echoed == *length {
                    echoed_total += echoed;
                } else {
                    verified = false;
                    break;
                }
            }
            Err(_) => {
                verified = false;
                break;
            }
        }
    }
    drop(handles);
    if verified && echoed_total == TOTAL_BYTES {
        println!("BULK Verified: {TOTAL_BYTES}");
    } else {
        println!("BULK Mismatch verify");
    }
}

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    let Ok(connection) = Connection::<KernelTransport>::connect_with("bulk", Retry::Forever) else {
        return;
    };
    probe_oversized_write(&connection);
    probe_budget(&connection);
    verification_round(&connection);
    drop(connection);
    println!("BULK Done");
}
