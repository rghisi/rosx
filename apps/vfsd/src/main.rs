#![no_std]

extern crate alloc;

use alloc::vec::Vec;
use core::cmp::min;
use usrlib::ipc::{Service, read_data};
use usrlib::println;
use vfs_protocol::wire::{self, Reply, Request, VfsError};
use usrlib::help;
use usrlib::help::Spec;
use vfsd::fs::{ActiveStore, RAM_DEVICE};

const SPEC: Spec = Spec {
    name: "vfsd",
    summary: "the VFS service, service vfs/vfsd0; clients: cp, rm, mkdir, rmdir, mount, format, ted and vfs; started by init, do not run by hand",
    usage: &["vfsd"],
    commands: &[],
    examples: &[],
};

struct VfsServer {
    fs: ActiveStore,
}

impl VfsServer {
    fn new() -> VfsServer {
        VfsServer {
            fs: ActiveStore::new(),
        }
    }

    fn run(&mut self) {
        if let Ok(service) = Service::bind(wire::SERVICE_NAME, "vfsd") {
            println!("[IPC Server] VFS");
            service.serve(|request| self.serve_one(&service, request));
        }
    }

    fn serve_one(&mut self, service: &Service, request: usrlib::ipc::Request<'_>) {
        let owner = request.peer().id();
        let frame = *request.data();
        match Request::decode(&frame) {
            Ok(wire_request) => self.dispatch(service, request, owner, wire_request),
            Err(error) => plain_reply(request, &Reply::Err(error)),
        }
    }

    fn dispatch(
        &mut self,
        service: &Service,
        request: usrlib::ipc::Request<'_>,
        owner: u32,
        wire: Request<'_>,
    ) {
        match wire {
            Request::Open { mode, name } => match self.fs.open(owner, mode, name) {
                Ok(handle) => plain_reply(request, &Reply::Opened { handle }),
                Err(error) => plain_reply(request, &Reply::Err(error)),
            },
            Request::Read {
                handle,
                offset,
                count,
            } => {
                let bounded = min(count as usize, wire::RPC_MAX_DATA_BYTES);
                let data = self.fs.read(owner, handle, offset, bounded);
                self.payload_reply(service, request, data, |token, total| {
                    Reply::ReadData { token, count: total }
                });
            }
            Request::Write {
                handle,
                offset,
                token,
            } => {
                let reply = self.write_reply(owner, handle, offset, token);
                plain_reply(request, &reply);
            }
            Request::Close { handle } => match self.fs.close(owner, handle) {
                Ok(()) => plain_reply(request, &Reply::Ack),
                Err(error) => plain_reply(request, &Reply::Err(error)),
            },
            Request::Delete { name } => match self.fs.delete(name) {
                Ok(()) => plain_reply(request, &Reply::Ack),
                Err(error) => plain_reply(request, &Reply::Err(error)),
            },
            Request::Stat { name } => match self.fs.stat(name) {
                Ok((kind, size)) => plain_reply(request, &Reply::Stat { kind, size }),
                Err(error) => plain_reply(request, &Reply::Err(error)),
            },
            Request::List { path } => {
                let blob = self.fs.list(path);
                self.payload_reply(service, request, blob, |token, total| {
                    Reply::Listed { token, total }
                });
            }
            Request::Mount { device, dir } => match self.fs.mount_device(device, dir) {
                Ok(()) if device == RAM_DEVICE => {
                    println!("[VFSD] mounted ram volume at {dir}");
                    plain_reply(request, &Reply::Ack);
                }
                Ok(()) => {
                    println!("[VFSD] mounted rxfs volume '{device}' at {dir}");
                    plain_reply(request, &Reply::Ack);
                }
                Err(error) => plain_reply(request, &Reply::Err(error)),
            },
            Request::Format { device } => match self.fs.format_device(device) {
                Ok(()) => {
                    println!("[VFSD] formatted rxfs volume on device '{device}'");
                    plain_reply(request, &Reply::Ack);
                }
                Err(error) => plain_reply(request, &Reply::Err(error)),
            },
            Request::MkDir { path } => match self.fs.mkdir(path) {
                Ok(()) => plain_reply(request, &Reply::Ack),
                Err(error) => plain_reply(request, &Reply::Err(error)),
            },
            Request::RmDir { path } => match self.fs.rmdir(path) {
                Ok(()) => plain_reply(request, &Reply::Ack),
                Err(error) => plain_reply(request, &Reply::Err(error)),
            },
        }
    }

    fn payload_reply(
        &mut self,
        service: &Service,
        request: usrlib::ipc::Request<'_>,
        payload: Result<Vec<u8>, VfsError>,
        reply_with: fn(u32, u32) -> Reply,
    ) {
        let payload = match payload {
            Err(error) => {
                plain_reply(request, &Reply::Err(error));
                return;
            }
            Ok(payload) => payload,
        };
        if payload.is_empty() {
            plain_reply(request, &Reply::Eof);
            return;
        }
        match service.attach(request.peer(), &payload) {
            Err(_) => plain_reply(request, &Reply::Err(VfsError::ServerResource)),
            Ok(object) => {
                let reply = reply_with(object.token(), payload.len() as u32);
                let _ = request.reply_holding(&reply.encode(), object);
            }
        }
    }

    fn write_reply(&mut self, owner: u32, handle: u32, offset: u64, token: u32) -> Reply {
        let payload = match read_data(token) {
            Err(_) => return Reply::Err(VfsError::BadHandle),
            Ok(payload) => payload,
        };
        match self.fs.write(owner, handle, offset, &payload) {
            Ok(written) => Reply::Written { bytes: written as u32 },
            Err(error) => Reply::Err(error),
        }
    }
}

fn plain_reply(request: usrlib::ipc::Request<'_>, reply: &Reply) {
    let _ = request.reply(&reply.encode());
}

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    let mut server = VfsServer::new();
    server.run();
}
