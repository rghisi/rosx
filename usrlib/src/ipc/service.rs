use crate::handle::UserConnectionHandle;
use crate::handle::UserFutureHandle;
use crate::ipc::connection::RETRY_DELAY_MS;
use crate::ipc::connection::attempt;
use crate::ipc::select::Waitable;
use crate::ipc::select::sealed::Sealed;
use crate::ipc::transport::{KernelTransport, Transport};
use crate::ipc::{DataObject, Frame, IpcError, Message, Retry, INSTANCE_NUMBER_CAP};
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::Cell;
use core::cell::RefCell;
use core::fmt::{self, Write};
use core::marker::PhantomData;

pub struct Peer<T: Transport = KernelTransport> {
    connection: UserConnectionHandle,
    _transport: PhantomData<fn() -> T>,
}

impl<T: Transport> fmt::Debug for Peer<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Peer")
            .field("connection", &self.connection)
            .finish()
    }
}

impl<T: Transport> Clone for Peer<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Transport> Copy for Peer<T> {}

impl<T: Transport> PartialEq for Peer<T> {
    fn eq(&self, other: &Self) -> bool {
        self.connection == other.connection
    }
}

impl<T: Transport> Eq for Peer<T> {}

impl<T: Transport> Peer<T> {
    pub fn id(self) -> u32 {
        self.connection.value() as u32
    }

    pub fn send(self, frame: &Frame) -> Result<(), IpcError> {
        let mut transport = T::new();
        transport.send_to(self.connection.value(), frame)
    }
}

pub struct Service<T: Transport = KernelTransport> {
    transport: RefCell<T>,
    binding: usize,
    held: RefCell<Vec<(u32, u32)>>,
    push_held: RefCell<Vec<(u32, u32)>>,
    parked: Cell<Option<UserFutureHandle>>,
    _not_send_sync: PhantomData<*const ()>,
}

const PUSH_HELD_LIMIT: usize = 32;

impl<T: Transport> Service<T> {
    pub fn bind(class: &str, stem: &str) -> Result<Self, IpcError> {
        Self::bind_with(class, stem, Retry::Attempts(1))
    }

    pub fn bind_with(class: &str, stem: &str, retry: Retry) -> Result<Self, IpcError> {
        let transport = RefCell::new(T::new());
        let mut binding = None;
        attempt(&transport, retry, |transport| match bind_scan(transport, class, stem) {
            Ok(handle) => {
                binding = Some(handle);
                Ok(())
            }
            Err(error) => Err(error),
        })?;
        Ok(Self {
            transport,
            binding: binding.ok_or(IpcError::Refused)?,
            held: RefCell::new(Vec::new()),
            push_held: RefCell::new(Vec::new()),
            parked: Cell::new(None),
            _not_send_sync: PhantomData,
        })
    }

    pub fn receive(&self) -> Result<Request<'_, T>, IpcError> {
        let future = self.parked_or_new()?;
        let message = self.transport.borrow_mut().wait(future);
        self.parked.set(None);
        let message = message?;
        let peer = Peer {
            connection: message.connection().ok_or(IpcError::Disconnected)?,
            _transport: PhantomData,
        };
        self.release_held_for(peer.id());
        Ok(Request {
            service: self,
            peer,
            message,
        })
    }

    pub fn serve(&self, mut handler: impl FnMut(Request<'_, T>)) -> ! {
        loop {
            match self.receive() {
                Ok(request) => handler(request),
                Err(_) => self.transport.borrow_mut().sleep(RETRY_DELAY_MS),
            }
        }
    }

    pub fn attach(&self, peer: Peer<T>, payload: &[u8]) -> Result<DataObject<'_>, IpcError> {
        let token = self
            .transport
            .borrow_mut()
            .attach_to(peer.connection.value(), payload)?;
        Ok(DataObject::new(token))
    }

    pub fn push_holding(
        &self,
        peer: Peer<T>,
        frame: &Frame,
        object: DataObject<'_>,
    ) -> Result<(), IpcError> {
        let token = object.token();
        core::mem::forget(object);
        let result = peer.send(frame);
        match result {
            Ok(()) => {
                let mut push_held = self.push_held.borrow_mut();
                let owned = push_held
                    .iter()
                    .filter(|(held_peer, _)| *held_peer == peer.id())
                    .count();
                if owned >= PUSH_HELD_LIMIT {
                    if let Some(position) = push_held
                        .iter()
                        .position(|(held_peer, _)| *held_peer == peer.id())
                    {
                        let (_, stale) = push_held.remove(position);
                        let _ = self.transport.borrow_mut().release(stale);
                    }
                }
                push_held.push((peer.id(), token));
            }
            Err(IpcError::Disconnected) => {
                let _ = self.transport.borrow_mut().release(token);
                self.release_push_held_for(peer.id());
            }
            Err(_) => {
                let _ = self.transport.borrow_mut().release(token);
            }
        }
        result
    }

    pub fn release_held(&self, peer: Peer<T>) {
        self.release_held_for(peer.id());
        self.release_push_held_for(peer.id());
    }

    fn parked_or_new(&self) -> Result<UserFutureHandle, IpcError> {
        if let Some(future) = self.parked.get() {
            return Ok(future);
        }
        let future = self
            .transport
            .borrow_mut()
            .accept(self.binding)
            .ok_or(IpcError::Refused)?;
        self.parked.set(Some(future));
        Ok(future)
    }

    fn release_held_for(&self, peer_id: u32) {
        let mut transport = self.transport.borrow_mut();
        let mut held = self.held.borrow_mut();
        let mut index = 0;
        while index < held.len() {
            if held[index].0 == peer_id {
                let (_, token) = held.remove(index);
                let _ = transport.release(token);
            } else {
                index += 1;
            }
        }
    }

    fn release_push_held_for(&self, peer_id: u32) {
        let mut transport = self.transport.borrow_mut();
        let mut push_held = self.push_held.borrow_mut();
        let mut index = 0;
        while index < push_held.len() {
            if push_held[index].0 == peer_id {
                let (_, token) = push_held.remove(index);
                let _ = transport.release(token);
            } else {
                index += 1;
            }
        }
    }
}

impl<T: Transport> Sealed for Service<T> {
    fn parked_receive(&self) -> Result<UserFutureHandle, IpcError> {
        self.parked_or_new()
    }
}

impl<T: Transport> Waitable for Service<T> {}

impl<T: Transport> Drop for Service<T> {
    fn drop(&mut self) {
        let transport = self.transport.get_mut();
        for (_, token) in self.held.get_mut().drain(..) {
            let _ = transport.release(token);
        }
        for (_, token) in self.push_held.get_mut().drain(..) {
            let _ = transport.release(token);
        }
    }
}

pub struct Request<'a, T: Transport = KernelTransport> {
    service: &'a Service<T>,
    peer: Peer<T>,
    message: Message,
}

impl<T: Transport> Request<'_, T> {
    pub fn peer(&self) -> Peer<T> {
        self.peer
    }

    pub fn data(&self) -> &Frame {
        self.message.data()
    }

    pub fn reply(self, frame: &Frame) -> Result<(), IpcError> {
        self.service
            .transport
            .borrow_mut()
            .send_to(self.peer.connection.value(), frame)
    }

    pub fn reply_holding(self, frame: &Frame, object: DataObject<'_>) -> Result<(), IpcError> {
        let token = object.token();
        core::mem::forget(object);
        let result = self
            .service
            .transport
            .borrow_mut()
            .send_to(self.peer.connection.value(), frame);
        self.service
            .held
            .borrow_mut()
            .push((self.peer.id(), token));
        result
    }
}

pub struct EventSource<T: Transport = KernelTransport> {
    transport: RefCell<T>,
    binding: usize,
    parked: Cell<Option<UserFutureHandle>>,
    _not_send_sync: PhantomData<*const ()>,
}

impl<T: Transport> EventSource<T> {
    pub fn bind(path: &str) -> Result<Self, IpcError> {
        let transport = RefCell::new(T::new());
        let binding = transport.borrow_mut().bind(path)?;
        Ok(Self {
            transport,
            binding,
            parked: Cell::new(None),
            _not_send_sync: PhantomData,
        })
    }

    pub fn receive(&self) -> Result<Frame, IpcError> {
        loop {
            let future = self.parked_or_new()?;
            let message = self.transport.borrow_mut().wait(future);
            self.parked.set(None);
            let message = message?;
            if message.connection().is_some() {
                continue;
            }
            return Ok(*message.data());
        }
    }

    fn parked_or_new(&self) -> Result<UserFutureHandle, IpcError> {
        if let Some(future) = self.parked.get() {
            return Ok(future);
        }
        let future = self
            .transport
            .borrow_mut()
            .accept(self.binding)
            .ok_or(IpcError::Refused)?;
        self.parked.set(Some(future));
        Ok(future)
    }
}

impl<T: Transport> Sealed for EventSource<T> {
    fn parked_receive(&self) -> Result<UserFutureHandle, IpcError> {
        self.parked_or_new()
    }
}

impl<T: Transport> Waitable for EventSource<T> {}

fn bind_scan<T: Transport>(
    transport: &mut T,
    class: &str,
    stem: &str,
) -> Result<usize, IpcError> {
    let mut name = String::with_capacity(class.len() + stem.len() + 3);
    name.push_str(class);
    name.push('/');
    name.push_str(stem);
    for index in 0..INSTANCE_NUMBER_CAP {
        let base = name.len();
        let _ = write!(name, "{index}");
        match transport.bind(&name) {
            Ok(binding) => return Ok(binding),
            Err(IpcError::AlreadyBound) => name.truncate(base),
            Err(error) => return Err(error),
        }
    }
    Err(IpcError::AlreadyBound)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handle::UserFutureHandle;
    use alloc::collections::VecDeque;
    use alloc::rc::Rc;
    use std::thread_local;
    use system::ipc::{KERNEL_EVENT_CONN, MESSAGE_PAYLOAD_BYTES};

    #[derive(Debug, PartialEq, Clone)]
    enum Event {
        Bind(String),
        Accept,
        Wait(u32),
        SendTo(u32, [u8; MESSAGE_PAYLOAD_BYTES]),
        AttachTo(u32, Vec<u8>),
        Release(u32),
        Sleep(u64),
    }

    #[derive(Default)]
    struct Script {
        events: Vec<Event>,
        bind_results: VecDeque<Result<usize, IpcError>>,
        accept_results: VecDeque<Option<UserFutureHandle>>,
        wait_results: VecDeque<Result<(u32, [u8; MESSAGE_PAYLOAD_BYTES]), IpcError>>,
        send_to_results: VecDeque<Result<(), IpcError>>,
    }

    thread_local! {
        static SCRIPT: RefCell<Option<Rc<RefCell<Script>>>> = RefCell::new(None);
    }

    const HELD_TOKEN: u32 = 0x3001;

    struct Fake {
        script: Rc<RefCell<Script>>,
    }

    impl Transport for Fake {
        fn new() -> Self {
            Fake {
                script: SCRIPT
                    .with(|slot| slot.borrow().clone())
                    .expect("the test installed the script"),
            }
        }

        fn connect(&mut self, _path: &str) -> Result<(), IpcError> {
            unimplemented!("the server-side script never connects")
        }

        fn list_services(&mut self, _class: &str) -> Result<Vec<String>, IpcError> {
            unimplemented!("the server-side script never lists services")
        }

        fn send(&mut self, _frame: &Frame) -> Result<(), IpcError> {
            unimplemented!("the server-side script never sends on a client connection")
        }

        fn receive(&mut self) -> Result<Message, IpcError> {
            unimplemented!("the server-side script never receives on a client connection")
        }

        fn receive_future(&mut self) -> Result<crate::handle::UserFutureHandle, IpcError> {
            unimplemented!("the server-side script never parks a receive")
        }

        fn wait_receive(
            &mut self,
            _future: crate::handle::UserFutureHandle,
            _limit: core::time::Duration,
        ) -> Result<crate::ipc::transport::WaitOutcome, IpcError> {
            unimplemented!("the server-side script never races a receive against a timer")
        }

        fn cancel(
            &mut self,
            _future: crate::handle::UserFutureHandle,
        ) -> Result<(), crate::error::CancelError> {
            unimplemented!("the server-side script never cancels a future")
        }

        fn attach(&mut self, _payload: &[u8]) -> Result<u32, IpcError> {
            unimplemented!("the server-side script never attaches on a client connection")
        }

        fn disconnect(&mut self) {
            unimplemented!("the server-side script never disconnects a client connection")
        }

        fn sleep(&mut self, ms: u64) {
            self.script.borrow_mut().events.push(Event::Sleep(ms));
        }

        fn bind(&mut self, name: &str) -> Result<usize, IpcError> {
            self.script
                .borrow_mut()
                .events
                .push(Event::Bind(String::from(name)));
            self.script
                .borrow_mut()
                .bind_results
                .pop_front()
                .unwrap_or(Err(IpcError::AlreadyBound))
        }

        fn accept(&mut self, _binding: usize) -> Option<UserFutureHandle> {
            self.script.borrow_mut().events.push(Event::Accept);
            self.script
                .borrow_mut()
                .accept_results
                .pop_front()
                .flatten()
        }

        fn wait(&mut self, future: UserFutureHandle) -> Result<Message, IpcError> {
            self.script
                .borrow_mut()
                .events
                .push(Event::Wait(future.value() as u32));
            let (connection, frame) = self
                .script
                .borrow_mut()
                .wait_results
                .pop_front()
                .unwrap_or(Ok((0, [0u8; MESSAGE_PAYLOAD_BYTES])))?;
            Ok(Message::new(system::ipc::Message::new(
                connection,
                &frame,
            )))
        }

        fn send_to(
            &mut self,
            connection: usize,
            frame: &Frame,
        ) -> Result<(), IpcError> {
            self.script.borrow_mut().events.push(Event::SendTo(
                connection as u32,
                *frame,
            ));
            self.script
                .borrow_mut()
                .send_to_results
                .pop_front()
                .unwrap_or(Ok(()))
        }

        fn attach_to(
            &mut self,
            connection: usize,
            payload: &[u8],
        ) -> Result<u32, IpcError> {
            self.script.borrow_mut().events.push(Event::AttachTo(
                connection as u32,
                payload.to_vec(),
            ));
            Ok(HELD_TOKEN)
        }

        fn release(&mut self, token: u32) -> Result<(), IpcError> {
            self.script.borrow_mut().events.push(Event::Release(token));
            Ok(())
        }
    }

    fn with_script<R>(script: Script, run: impl FnOnce(&Rc<RefCell<Script>>) -> R) -> R {
        SCRIPT.with(|slot| {
            let shared = Rc::new(RefCell::new(script));
            *slot.borrow_mut() = Some(Rc::clone(&shared));
            let result = run(&shared);
            *slot.borrow_mut() = None;
            result
        })
    }

    fn events(script: &Rc<RefCell<Script>>) -> Vec<Event> {
        script.borrow().events.clone()
    }

    fn binding() -> usize {
        0x1001
    }

    fn future() -> UserFutureHandle {
        UserFutureHandle::from_token(0x2001).expect("a valid future token")
    }

    #[test]
    fn bind_walks_the_instance_numbers_until_one_answers() {
        with_script(
            Script {
                bind_results: VecDeque::from([
                    Err(IpcError::AlreadyBound),
                    Ok(binding()),
                ]),
                ..Script::default()
            },
            |script| {
                let _service = Service::<Fake>::bind("class", "stem").unwrap();
                assert_eq!(
                    events(script),
                    vec![
                        Event::Bind(String::from("class/stem0")),
                        Event::Bind(String::from("class/stem1")),
                    ]
                );
            },
        );
    }

    #[test]
    fn bind_answers_already_bound_when_every_instance_is_taken() {
        with_script(
            Script {
                bind_results: VecDeque::from([Err(IpcError::AlreadyBound)]),
                ..Script::default()
            },
            |script| {
                assert!(matches!(
                    Service::<Fake>::bind("class", "stem"),
                    Err(IpcError::AlreadyBound)
                ));
                assert_eq!(events(script).len(), INSTANCE_NUMBER_CAP);
            },
        );
    }

    #[test]
    fn a_bind_error_that_is_not_already_bound_stops_the_scan() {
        with_script(
            Script {
                bind_results: VecDeque::from([Err(IpcError::InvalidName)]),
                ..Script::default()
            },
            |script| {
                assert!(matches!(
                    Service::<Fake>::bind("class", "stem"),
                    Err(IpcError::InvalidName)
                ));
                assert_eq!(
                    events(script),
                    vec![Event::Bind(String::from("class/stem0"))]
                );
            },
        );
    }

    #[test]
    fn receive_answers_a_request_with_its_peer_and_frame() {
        with_script(
            Script {
                bind_results: VecDeque::from([Ok(binding())]),
                accept_results: VecDeque::from([Some(future())]),
                wait_results: VecDeque::from([Ok((
                    0x1001,
                    [9u8; MESSAGE_PAYLOAD_BYTES],
                ))]),
                ..Script::default()
            },
            |script| {
                let service = Service::<Fake>::bind("class", "stem").unwrap();
                let request = service.receive().unwrap();
                assert_eq!(request.peer().id(), 0x1001);
                assert_eq!(request.data(), &[9u8; MESSAGE_PAYLOAD_BYTES]);
                assert_eq!(
                    events(script),
                    vec![
                        Event::Bind(String::from("class/stem0")),
                        Event::Accept,
                        Event::Wait(0x2001),
                    ]
                );
            },
        );
    }

    #[test]
    fn reply_sends_the_frame_to_the_peers_connection() {
        with_script(
            Script {
                bind_results: VecDeque::from([Ok(binding())]),
                accept_results: VecDeque::from([Some(future())]),
                wait_results: VecDeque::from([Ok((
                    0x1001,
                    [5u8; MESSAGE_PAYLOAD_BYTES],
                ))]),
                ..Script::default()
            },
            |script| {
                let service = Service::<Fake>::bind("class", "stem").unwrap();
                let request = service.receive().unwrap();
                request.reply(&[6u8; MESSAGE_PAYLOAD_BYTES]).unwrap();
                assert!(events(script).contains(&Event::SendTo(
                    0x1001,
                    [6u8; MESSAGE_PAYLOAD_BYTES]
                )));
            },
        );
    }

    #[test]
    fn a_holding_reply_is_released_by_the_same_peers_next_request() {
        with_script(
            Script {
                bind_results: VecDeque::from([Ok(binding())]),
                accept_results: VecDeque::from([
                    Some(future()),
                    Some(future()),
                    Some(future()),
                ]),
                wait_results: VecDeque::from([
                    Ok((0x1001, [1u8; MESSAGE_PAYLOAD_BYTES])),
                    Ok((0x2002, [2u8; MESSAGE_PAYLOAD_BYTES])),
                    Ok((0x1001, [3u8; MESSAGE_PAYLOAD_BYTES])),
                ]),
                ..Script::default()
            },
            |script| {
                let service = Service::<Fake>::bind("class", "stem").unwrap();
                let request = service.receive().unwrap();
                let object = service.attach(request.peer(), b"held").unwrap();
                request
                    .reply_holding(&[4u8; MESSAGE_PAYLOAD_BYTES], object)
                    .unwrap();
                let request = service.receive().unwrap();
                assert_eq!(request.peer().id(), 0x2002);
                assert!(!events(script).contains(&Event::Release(HELD_TOKEN)));
                let request = service.receive().unwrap();
                assert_eq!(request.peer().id(), 0x1001);
                assert!(events(script).contains(&Event::Release(HELD_TOKEN)));
            },
        );
    }

    #[test]
    fn dropping_the_service_releases_its_held_objects() {
        with_script(
            Script {
                bind_results: VecDeque::from([Ok(binding())]),
                accept_results: VecDeque::from([Some(future())]),
                wait_results: VecDeque::from([Ok((
                    0x1001,
                    [7u8; MESSAGE_PAYLOAD_BYTES],
                ))]),
                ..Script::default()
            },
            |script| {
                let service = Service::<Fake>::bind("class", "stem").unwrap();
                let request = service.receive().unwrap();
                let object = service.attach(request.peer(), b"held").unwrap();
                request
                    .reply_holding(&[8u8; MESSAGE_PAYLOAD_BYTES], object)
                    .unwrap();
                drop(service);
                assert!(events(script).contains(&Event::Release(HELD_TOKEN)));
            },
        );
    }

    #[test]
    fn serve_sleeps_before_retrying_a_failed_receive() {
        with_script(
            Script {
                bind_results: VecDeque::from([Ok(binding())]),
                accept_results: VecDeque::from([None, Some(future())]),
                wait_results: VecDeque::from([Ok((
                    0x1001,
                    [5u8; MESSAGE_PAYLOAD_BYTES],
                ))]),
                ..Script::default()
            },
            |script| {
                let service = Service::<Fake>::bind("class", "stem").unwrap();
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    service.serve(|_request| panic!("the handler stops the loop"));
                }));
                assert!(outcome.is_err());
                assert_eq!(
                    events(script),
                    vec![
                        Event::Bind(String::from("class/stem0")),
                        Event::Accept,
                        Event::Sleep(100),
                        Event::Accept,
                        Event::Wait(0x2001),
                    ]
                );
            },
        );
    }

    #[test]
    fn peer_send_routes_the_frame_to_its_connection() {
        with_script(
            Script {
                bind_results: VecDeque::from([Ok(binding())]),
                accept_results: VecDeque::from([Some(future())]),
                wait_results: VecDeque::from([Ok((
                    0x1001,
                    [5u8; MESSAGE_PAYLOAD_BYTES],
                ))]),
                ..Script::default()
            },
            |script| {
                let service = Service::<Fake>::bind("class", "stem").unwrap();
                let request = service.receive().unwrap();
                request.peer().send(&[6u8; MESSAGE_PAYLOAD_BYTES]).unwrap();
                assert!(events(script).contains(&Event::SendTo(
                    0x1001,
                    [6u8; MESSAGE_PAYLOAD_BYTES]
                )));
            },
        );
    }

    #[test]
    fn an_event_source_answers_the_next_kernel_event_frame() {
        with_script(
            Script {
                bind_results: VecDeque::from([Ok(binding())]),
                accept_results: VecDeque::from([Some(future())]),
                wait_results: VecDeque::from([Ok((
                    KERNEL_EVENT_CONN,
                    [9u8; MESSAGE_PAYLOAD_BYTES],
                ))]),
                ..Script::default()
            },
            |script| {
                let source = EventSource::<Fake>::bind("input/ps2keyboard0").unwrap();
                assert_eq!(source.receive().unwrap(), [9u8; MESSAGE_PAYLOAD_BYTES]);
                assert!(events(script).contains(&Event::Bind(String::from(
                    "input/ps2keyboard0"
                ))));
            },
        );
    }

    #[test]
    fn an_event_source_skips_a_message_that_carries_a_connection() {
        with_script(
            Script {
                bind_results: VecDeque::from([Ok(binding())]),
                accept_results: VecDeque::from([Some(future()), Some(future())]),
                wait_results: VecDeque::from([
                    Ok((0x1001, [1u8; MESSAGE_PAYLOAD_BYTES])),
                    Ok((KERNEL_EVENT_CONN, [2u8; MESSAGE_PAYLOAD_BYTES])),
                ]),
                ..Script::default()
            },
            |script| {
                let source = EventSource::<Fake>::bind("input/ps2keyboard0").unwrap();
                assert_eq!(source.receive().unwrap(), [2u8; MESSAGE_PAYLOAD_BYTES]);
                let waits = events(script)
                    .iter()
                    .filter(|event| **event == Event::Wait(0x2001))
                    .count();
                assert_eq!(waits, 2);
            },
        );
    }

    #[test]
    fn an_event_source_bind_propagates_the_refusal() {
        with_script(Script::default(), |script| {
            assert!(matches!(
                EventSource::<Fake>::bind("input/taken0"),
                Err(IpcError::AlreadyBound)
            ));
            assert_eq!(
                events(script),
                vec![Event::Bind(String::from("input/taken0"))]
            );
        });
    }

    fn peer() -> Peer<Fake> {
        Peer {
            connection: UserConnectionHandle::from_token(0x1001)
                .expect("a valid connection token"),
            _transport: PhantomData,
        }
    }

    fn count_events(script: &Rc<RefCell<Script>>, wanted: Event) -> usize {
        events(script)
            .iter()
            .filter(|event| **event == wanted)
            .count()
    }

    #[test]
    fn a_service_parks_its_receive_and_reuses_the_park() {
        with_script(
            Script {
                bind_results: VecDeque::from([Ok(binding())]),
                accept_results: VecDeque::from([Some(future())]),
                wait_results: VecDeque::from([Ok((
                    0x1001,
                    [7u8; MESSAGE_PAYLOAD_BYTES],
                ))]),
                ..Script::default()
            },
            |script| {
                let service = Service::<Fake>::bind("class", "stem").unwrap();
                Sealed::parked_receive(&service).unwrap();
                Sealed::parked_receive(&service).unwrap();
                let request = service.receive().unwrap();
                assert_eq!(request.data(), &[7u8; MESSAGE_PAYLOAD_BYTES]);
                assert_eq!(count_events(script, Event::Accept), 1);
            },
        );
    }

    #[test]
    fn a_failed_service_wait_clears_the_park_so_the_next_receive_re_accepts() {
        with_script(
            Script {
                bind_results: VecDeque::from([Ok(binding())]),
                accept_results: VecDeque::from([Some(future()), Some(future())]),
                wait_results: VecDeque::from([
                    Err(IpcError::Disconnected),
                    Ok((0x1001, [8u8; MESSAGE_PAYLOAD_BYTES])),
                ]),
                ..Script::default()
            },
            |script| {
                let service = Service::<Fake>::bind("class", "stem").unwrap();
                assert!(matches!(service.receive(), Err(IpcError::Disconnected)));
                let request = service.receive().unwrap();
                assert_eq!(request.data(), &[8u8; MESSAGE_PAYLOAD_BYTES]);
                assert_eq!(count_events(script, Event::Accept), 2);
            },
        );
    }

    #[test]
    fn an_event_source_parks_its_receive_and_reuses_the_park() {
        with_script(
            Script {
                bind_results: VecDeque::from([Ok(binding())]),
                accept_results: VecDeque::from([Some(future())]),
                wait_results: VecDeque::from([Ok((
                    KERNEL_EVENT_CONN,
                    [9u8; MESSAGE_PAYLOAD_BYTES],
                ))]),
                ..Script::default()
            },
            |script| {
                let source = EventSource::<Fake>::bind("input/ps2keyboard0").unwrap();
                Sealed::parked_receive(&source).unwrap();
                assert_eq!(source.receive().unwrap(), [9u8; MESSAGE_PAYLOAD_BYTES]);
                assert_eq!(count_events(script, Event::Accept), 1);
            },
        );
    }

    #[test]
    fn a_push_holding_sends_and_holds_until_the_service_drops() {
        with_script(
            Script {
                bind_results: VecDeque::from([Ok(binding())]),
                ..Script::default()
            },
            |script| {
                let service = Service::<Fake>::bind("class", "stem").unwrap();
                let object = service.attach(peer(), &[1, 2, 3]).unwrap();
                service
                    .push_holding(peer(), &[4u8; MESSAGE_PAYLOAD_BYTES], object)
                    .unwrap();
                assert!(events(script).contains(&Event::AttachTo(0x1001, vec![1, 2, 3])));
                assert!(events(script).contains(&Event::SendTo(
                    0x1001,
                    [4u8; MESSAGE_PAYLOAD_BYTES]
                )));
                assert_eq!(count_events(script, Event::Release(HELD_TOKEN)), 0);
                drop(service);
                assert_eq!(count_events(script, Event::Release(HELD_TOKEN)), 1);
            },
        );
    }

    #[test]
    fn a_push_holding_cap_evicts_the_oldest_for_that_peer() {
        with_script(
            Script {
                bind_results: VecDeque::from([Ok(binding())]),
                ..Script::default()
            },
            |script| {
                let service = Service::<Fake>::bind("class", "stem").unwrap();
                for _ in 0..33 {
                    let object = service.attach(peer(), &[1]).unwrap();
                    service
                        .push_holding(peer(), &[5u8; MESSAGE_PAYLOAD_BYTES], object)
                        .unwrap();
                }
                assert_eq!(
                    count_events(
                        script,
                        Event::SendTo(0x1001, [5u8; MESSAGE_PAYLOAD_BYTES])
                    ),
                    33
                );
                assert_eq!(count_events(script, Event::Release(HELD_TOKEN)), 1);
            },
        );
    }

    #[test]
    fn a_disconnected_push_releases_the_peers_held_objects() {
        with_script(
            Script {
                bind_results: VecDeque::from([Ok(binding())]),
                send_to_results: VecDeque::from([
                    Ok(()),
                    Ok(()),
                    Err(IpcError::Disconnected),
                ]),
                ..Script::default()
            },
            |script| {
                let service = Service::<Fake>::bind("class", "stem").unwrap();
                for _ in 0..2 {
                    let object = service.attach(peer(), &[1]).unwrap();
                    service
                        .push_holding(peer(), &[6u8; MESSAGE_PAYLOAD_BYTES], object)
                        .unwrap();
                }
                let object = service.attach(peer(), &[1]).unwrap();
                assert!(matches!(
                    service.push_holding(peer(), &[6u8; MESSAGE_PAYLOAD_BYTES], object),
                    Err(IpcError::Disconnected)
                ));
                assert_eq!(count_events(script, Event::Release(HELD_TOKEN)), 3);
            },
        );
    }

    #[test]
    fn a_congested_push_releases_just_the_pushed_object() {
        with_script(
            Script {
                bind_results: VecDeque::from([Ok(binding())]),
                send_to_results: VecDeque::from([Ok(()), Err(IpcError::Congested)]),
                ..Script::default()
            },
            |script| {
                let service = Service::<Fake>::bind("class", "stem").unwrap();
                let object = service.attach(peer(), &[1]).unwrap();
                service
                    .push_holding(peer(), &[7u8; MESSAGE_PAYLOAD_BYTES], object)
                    .unwrap();
                let object = service.attach(peer(), &[1]).unwrap();
                assert!(matches!(
                    service.push_holding(peer(), &[7u8; MESSAGE_PAYLOAD_BYTES], object),
                    Err(IpcError::Congested)
                ));
                assert_eq!(count_events(script, Event::Release(HELD_TOKEN)), 1);
                drop(service);
                assert_eq!(count_events(script, Event::Release(HELD_TOKEN)), 2);
            },
        );
    }

    #[test]
    fn release_held_frees_every_object_of_one_peer() {
        with_script(
            Script {
                bind_results: VecDeque::from([Ok(binding())]),
                send_to_results: VecDeque::from([Ok(()), Ok(())]),
                ..Script::default()
            },
            |script| {
                let service = Service::<Fake>::bind("class", "stem").unwrap();
                for _ in 0..2 {
                    let object = service.attach(peer(), &[1]).unwrap();
                    service
                        .push_holding(peer(), &[6u8; MESSAGE_PAYLOAD_BYTES], object)
                        .unwrap();
                }
                service.release_held(peer());
                assert_eq!(count_events(script, Event::Release(HELD_TOKEN)), 2);
                drop(service);
                assert_eq!(count_events(script, Event::Release(HELD_TOKEN)), 2);
            },
        );
    }

    #[test]
    fn a_bind_with_retries_until_the_scan_answers() {
        with_script(
            Script {
                bind_results: VecDeque::from([
                    Err(IpcError::ServiceNotFound),
                    Ok(binding()),
                ]),
                ..Script::default()
            },
            |script| {
                let _service =
                    Service::<Fake>::bind_with("class", "stem", Retry::Attempts(5)).unwrap();
                assert_eq!(
                    events(script),
                    vec![
                        Event::Bind(String::from("class/stem0")),
                        Event::Sleep(RETRY_DELAY_MS),
                        Event::Bind(String::from("class/stem0")),
                    ]
                );
            },
        );
    }
}
