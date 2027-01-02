use crate::error::CancelError;
use crate::error::DataError;
use crate::handle::UserFutureHandle;
use crate::ipc::connection::Connection;
use crate::ipc::select::Waitable;
use crate::ipc::select::sealed::Sealed;
use crate::ipc::transport::KernelTransport;
use crate::ipc::transport::Transport;
use crate::ipc::transport::WaitOutcome;
use crate::ipc::{DataObject, Frame, IpcError, Message};
use crate::syscall::Syscall;
use alloc::vec::Vec;
use core::cell::Cell;
use core::cell::RefCell;
use core::time::Duration;

const HELD_OBJECT_LIMIT: usize = 32;

pub struct Channel<T: Transport = KernelTransport> {
    connection: Connection<T>,
    parked: Cell<Option<UserFutureHandle>>,
    held: RefCell<Vec<u32>>,
}

impl<T: Transport> Channel<T> {
    pub(crate) fn new(connection: Connection<T>) -> Self {
        Self {
            connection,
            parked: Cell::new(None),
            held: RefCell::new(Vec::new()),
        }
    }

    pub fn send(&self, frame: &Frame) -> Result<(), IpcError> {
        self.connection.transport().borrow_mut().send(frame)
    }

    pub fn send_holding(&self, frame: &Frame, object: DataObject<'_>) -> Result<(), IpcError> {
        let token = object.token();
        core::mem::forget(object);
        let result = self.connection.transport().borrow_mut().send(frame);
        match result {
            Ok(()) => {
                let mut held = self.held.borrow_mut();
                held.push(token);
                if held.len() > HELD_OBJECT_LIMIT {
                    let evicted = held.remove(0);
                    let _ = self.connection.transport().borrow_mut().release(evicted);
                }
                Ok(())
            }
            Err(IpcError::Disconnected) => {
                let _ = self.connection.transport().borrow_mut().release(token);
                let mut held = self.held.borrow_mut();
                for stale in held.drain(..) {
                    let _ = self.connection.transport().borrow_mut().release(stale);
                }
                Err(IpcError::Disconnected)
            }
            Err(error) => {
                let _ = self.connection.transport().borrow_mut().release(token);
                Err(error)
            }
        }
    }

    pub fn release(&self, token: u32) -> Result<(), IpcError> {
        let result = self.connection.transport().borrow_mut().release(token);
        let already_released = matches!(&result, Err(IpcError::Data(DataError::NotFound)));
        if result.is_ok() || already_released {
            self.held.borrow_mut().retain(|held| *held != token);
        }
        if already_released { Ok(()) } else { result }
    }

    pub fn receive(&self) -> Result<Message, IpcError> {
        let future = self.parked_or_new()?;
        let message = self.connection.transport().borrow_mut().wait(future);
        self.parked.set(None);
        message
    }

    pub fn try_receive(&self) -> Result<Option<Message>, IpcError> {
        let future = self.parked_or_new()?;
        if !Syscall::is_future_completed(future) {
            return Ok(None);
        }
        let message = self.connection.transport().borrow_mut().wait(future);
        self.parked.set(None);
        message.map(Some)
    }

    pub fn receive_timeout(&self, limit: Duration) -> Result<Option<Message>, IpcError> {
        let future = self.parked_or_new()?;
        let outcome = self
            .connection
            .transport()
            .borrow_mut()
            .wait_receive(future, limit);
        match outcome {
            Ok(WaitOutcome::Message) => {
                let message = self.connection.transport().borrow_mut().wait(future);
                self.parked.set(None);
                message.map(Some)
            }
            Ok(WaitOutcome::Timeout) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn attach(&self, payload: &[u8]) -> Result<DataObject<'_>, IpcError> {
        let token = self.connection.transport().borrow_mut().attach(payload)?;
        Ok(DataObject::new(token))
    }

    fn parked_or_new(&self) -> Result<UserFutureHandle, IpcError> {
        if let Some(future) = self.parked.get() {
            return Ok(future);
        }
        let future = self.connection.transport().borrow_mut().receive_future()?;
        self.parked.set(Some(future));
        Ok(future)
    }
}

impl<T: Transport> Sealed for Channel<T> {
    fn parked_receive(&self) -> Result<UserFutureHandle, IpcError> {
        self.parked_or_new()
    }
}

impl<T: Transport> Waitable for Channel<T> {}

impl<T: Transport> Drop for Channel<T> {
    fn drop(&mut self) {
        let Some(future) = self.parked.get() else {
            return;
        };
        let mut transport = self.connection.transport().borrow_mut();
        match transport.cancel(future) {
            Ok(()) => {}
            Err(CancelError::AlreadyCompleted) => {
                let _ = transport.wait(future);
            }
            Err(CancelError::Consumed | CancelError::NotCancellable) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::Retry;
    use alloc::collections::VecDeque;
    use alloc::rc::Rc;
    use alloc::string::String;
    use std::thread_local;
    use system::ipc::MESSAGE_PAYLOAD_BYTES;

    #[derive(Debug, PartialEq, Clone)]
    enum Event {
        Connect(String),
        ReceiveFuture,
        WaitReceive(u32, u64),
        Wait(u32),
        Send([u8; MESSAGE_PAYLOAD_BYTES]),
        Cancel(u32),
        Release(u32),
        Disconnect,
    }

    #[derive(Default)]
    struct Script {
        events: Vec<Event>,
        connect_results: VecDeque<Result<(), IpcError>>,
        future_results: VecDeque<Result<u32, IpcError>>,
        outcome_results: VecDeque<Result<WaitOutcome, IpcError>>,
        wait_results: VecDeque<Result<[u8; MESSAGE_PAYLOAD_BYTES], IpcError>>,
        cancel_results: VecDeque<Result<(), CancelError>>,
        send_results: VecDeque<Result<(), IpcError>>,
        release_results: VecDeque<Result<(), IpcError>>,
    }

    thread_local! {
        static SCRIPT: RefCell<Option<Rc<RefCell<Script>>>> = RefCell::new(None);
    }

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

        fn connect(&mut self, path: &str) -> Result<(), IpcError> {
            self.script
                .borrow_mut()
                .events
                .push(Event::Connect(String::from(path)));
            self.script
                .borrow_mut()
                .connect_results
                .pop_front()
                .unwrap_or(Err(IpcError::ServiceNotFound))
        }

        fn list_services(&mut self, _class: &str) -> Result<Vec<String>, IpcError> {
            unimplemented!("the channel script never lists services")
        }

        fn send(&mut self, frame: &Frame) -> Result<(), IpcError> {
            self.script.borrow_mut().events.push(Event::Send(*frame));
            self.script
                .borrow_mut()
                .send_results
                .pop_front()
                .unwrap_or(Ok(()))
        }

        fn receive(&mut self) -> Result<Message, IpcError> {
            unimplemented!("the channel script never receives without parking")
        }

        fn receive_future(&mut self) -> Result<UserFutureHandle, IpcError> {
            self.script.borrow_mut().events.push(Event::ReceiveFuture);
            let token = self
                .script
                .borrow_mut()
                .future_results
                .pop_front()
                .unwrap_or(Err(IpcError::Disconnected))?;
            UserFutureHandle::from_token(token as usize).ok_or(IpcError::Disconnected)
        }

        fn wait_receive(
            &mut self,
            future: UserFutureHandle,
            limit: Duration,
        ) -> Result<WaitOutcome, IpcError> {
            self.script
                .borrow_mut()
                .events
                .push(Event::WaitReceive(future.value() as u32, limit.as_millis() as u64));
            self.script
                .borrow_mut()
                .outcome_results
                .pop_front()
                .unwrap_or(Ok(WaitOutcome::Timeout))
        }

        fn cancel(&mut self, future: UserFutureHandle) -> Result<(), CancelError> {
            self.script
                .borrow_mut()
                .events
                .push(Event::Cancel(future.value() as u32));
            self.script
                .borrow_mut()
                .cancel_results
                .pop_front()
                .unwrap_or(Ok(()))
        }

        fn attach(&mut self, _payload: &[u8]) -> Result<u32, IpcError> {
            unimplemented!("the channel script never attaches")
        }

        fn disconnect(&mut self) {
            self.script.borrow_mut().events.push(Event::Disconnect);
        }

        fn sleep(&mut self, _ms: u64) {
            unimplemented!("the channel script never sleeps")
        }

        fn bind(
            &mut self,
            _name: &str,
        ) -> Result<usize, IpcError> {
            unimplemented!("the channel script never binds")
        }

        fn accept(
            &mut self,
            _binding: usize,
        ) -> Option<UserFutureHandle> {
            unimplemented!("the channel script never accepts")
        }

        fn wait(&mut self, future: UserFutureHandle) -> Result<Message, IpcError> {
            self.script
                .borrow_mut()
                .events
                .push(Event::Wait(future.value() as u32));
            let frame = self
                .script
                .borrow_mut()
                .wait_results
                .pop_front()
                .transpose()?
                .unwrap_or([0u8; MESSAGE_PAYLOAD_BYTES]);
            Ok(Message::new(system::ipc::Message::new(0, &frame)))
        }

        fn send_to(
            &mut self,
            _connection: usize,
            _frame: &Frame,
        ) -> Result<(), IpcError> {
            unimplemented!("the channel script never sends to a peer")
        }

        fn attach_to(
            &mut self,
            _connection: usize,
            _payload: &[u8],
        ) -> Result<u32, IpcError> {
            unimplemented!("the channel script never attaches to a peer")
        }

        fn release(&mut self, token: u32) -> Result<(), IpcError> {
            self.script.borrow_mut().events.push(Event::Release(token));
            self.script
                .borrow_mut()
                .release_results
                .pop_front()
                .unwrap_or(Ok(()))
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

    fn connected_channel() -> Channel<Fake> {
        Connection::<Fake>::connect_path_with("svc/one", Retry::Attempts(1))
            .expect("the script connects")
            .into_channel()
    }

    fn held_object(token: u32) -> DataObject<'static> {
        DataObject::new(token)
    }

    #[test]
    fn a_timeout_keeps_the_parked_receive_for_the_next_wait() {
        with_script(
            Script {
                connect_results: VecDeque::from([Ok(())]),
                future_results: VecDeque::from([Ok(5)]),
                outcome_results: VecDeque::from([
                    Ok(WaitOutcome::Timeout),
                    Ok(WaitOutcome::Message),
                ]),
                wait_results: VecDeque::from([Ok([9u8; MESSAGE_PAYLOAD_BYTES])]),
                ..Script::default()
            },
            |script| {
                let channel = connected_channel();
                assert!(channel
                    .receive_timeout(Duration::from_millis(10))
                    .unwrap()
                    .is_none());
                let message = channel
                    .receive_timeout(Duration::from_millis(10))
                    .unwrap()
                    .expect("the parked receive delivers");
                assert_eq!(message.data(), &[9u8; MESSAGE_PAYLOAD_BYTES]);
                assert_eq!(
                    events(script),
                    vec![
                        Event::Connect(String::from("svc/one")),
                        Event::ReceiveFuture,
                        Event::WaitReceive(5, 10),
                        Event::WaitReceive(5, 10),
                        Event::Wait(5),
                    ]
                );
            },
        );
    }

    #[test]
    fn a_failed_timed_receive_keeps_the_park_for_a_later_retry() {
        with_script(
            Script {
                connect_results: VecDeque::from([Ok(())]),
                future_results: VecDeque::from([Ok(5)]),
                outcome_results: VecDeque::from([Err(IpcError::Congested)]),
                ..Script::default()
            },
            |script| {
                let channel = connected_channel();
                assert!(matches!(
                    channel.receive_timeout(Duration::from_millis(10)),
                    Err(IpcError::Congested)
                ));
                drop(channel);
                assert_eq!(
                    events(script),
                    vec![
                        Event::Connect(String::from("svc/one")),
                        Event::ReceiveFuture,
                        Event::WaitReceive(5, 10),
                        Event::Cancel(5),
                        Event::Disconnect,
                    ]
                );
            },
        );
    }

    #[test]
    fn a_queued_message_is_delivered_to_the_first_park() {
        with_script(
            Script {
                connect_results: VecDeque::from([Ok(())]),
                future_results: VecDeque::from([Ok(5)]),
                wait_results: VecDeque::from([Ok([7u8; MESSAGE_PAYLOAD_BYTES])]),
                ..Script::default()
            },
            |script| {
                let channel = connected_channel();
                let message = channel.receive().unwrap();
                assert_eq!(message.data(), &[7u8; MESSAGE_PAYLOAD_BYTES]);
                assert_eq!(
                    events(script),
                    vec![
                        Event::Connect(String::from("svc/one")),
                        Event::ReceiveFuture,
                        Event::Wait(5),
                    ]
                );
            },
        );
    }

    #[test]
    fn a_failed_receive_clears_the_park_so_the_drop_stays_quiet() {
        with_script(
            Script {
                connect_results: VecDeque::from([Ok(())]),
                future_results: VecDeque::from([Ok(5)]),
                wait_results: VecDeque::from([Err(IpcError::Disconnected)]),
                ..Script::default()
            },
            |script| {
                let channel = connected_channel();
                assert!(matches!(channel.receive(), Err(IpcError::Disconnected)));
                drop(channel);
                assert_eq!(
                    events(script),
                    vec![
                        Event::Connect(String::from("svc/one")),
                        Event::ReceiveFuture,
                        Event::Wait(5),
                        Event::Disconnect,
                    ]
                );
            },
        );
    }

    #[test]
    fn dropping_a_channel_cancels_its_parked_receive_before_disconnecting() {
        with_script(
            Script {
                connect_results: VecDeque::from([Ok(())]),
                future_results: VecDeque::from([Ok(5)]),
                outcome_results: VecDeque::from([Ok(WaitOutcome::Timeout)]),
                cancel_results: VecDeque::from([Ok(())]),
                ..Script::default()
            },
            |script| {
                let channel = connected_channel();
                assert!(channel
                    .receive_timeout(Duration::from_millis(10))
                    .unwrap()
                    .is_none());
                drop(channel);
                assert_eq!(
                    events(script),
                    vec![
                        Event::Connect(String::from("svc/one")),
                        Event::ReceiveFuture,
                        Event::WaitReceive(5, 10),
                        Event::Cancel(5),
                        Event::Disconnect,
                    ]
                );
            },
        );
    }

    #[test]
    fn dropping_a_channel_drains_a_completed_receive_before_disconnecting() {
        with_script(
            Script {
                connect_results: VecDeque::from([Ok(())]),
                future_results: VecDeque::from([Ok(5)]),
                outcome_results: VecDeque::from([Ok(WaitOutcome::Timeout)]),
                cancel_results: VecDeque::from([Err(CancelError::AlreadyCompleted)]),
                wait_results: VecDeque::from([Ok([9u8; MESSAGE_PAYLOAD_BYTES])]),
                ..Script::default()
            },
            |script| {
                let channel = connected_channel();
                assert!(channel
                    .receive_timeout(Duration::from_millis(10))
                    .unwrap()
                    .is_none());
                drop(channel);
                assert_eq!(
                    events(script),
                    vec![
                        Event::Connect(String::from("svc/one")),
                        Event::ReceiveFuture,
                        Event::WaitReceive(5, 10),
                        Event::Cancel(5),
                        Event::Wait(5),
                        Event::Disconnect,
                    ]
                );
            },
        );
    }

    #[test]
    fn a_held_push_survives_later_sends_until_the_cap_evicts_it() {
        let sends: VecDeque<Result<(), IpcError>> =
            (0..33).map(|_| Ok(())).collect();
        with_script(
            Script {
                connect_results: VecDeque::from([Ok(())]),
                send_results: sends,
                ..Script::default()
            },
            |script| {
                let channel = connected_channel();
                for index in 0..33u32 {
                    let frame = [0u8; MESSAGE_PAYLOAD_BYTES];
                    channel
                        .send_holding(&frame, held_object(0x3000 + index))
                        .unwrap();
                }
                let events = events(script);
                let releases: Vec<u32> = events
                    .iter()
                    .filter_map(|event| match event {
                        Event::Release(token) => Some(*token),
                        _ => None,
                    })
                    .collect();
                assert_eq!(releases, vec![0x3000], "only the cap eviction releases");
                let sends_seen = events
                    .iter()
                    .filter(|event| matches!(event, Event::Send(_)))
                    .count();
                assert_eq!(sends_seen, 33);
            },
        );
    }

    #[test]
    fn release_removes_a_held_push_before_the_cap_eviction() {
        let sends: VecDeque<Result<(), IpcError>> = (0..33).map(|_| Ok(())).collect();
        with_script(
            Script {
                connect_results: VecDeque::from([Ok(())]),
                send_results: sends,
                ..Script::default()
            },
            |script| {
                let channel = connected_channel();
                let frame = [0u8; MESSAGE_PAYLOAD_BYTES];
                for index in 0..2u32 {
                    channel
                        .send_holding(&frame, held_object(0x3000 + index))
                        .unwrap();
                }
                channel.release(0x3000).unwrap();
                for index in 2..33u32 {
                    channel
                        .send_holding(&frame, held_object(0x3000 + index))
                        .unwrap();
                }
                let releases: Vec<u32> = events(script)
                    .iter()
                    .filter_map(|event| match event {
                        Event::Release(token) => Some(*token),
                        _ => None,
                    })
                    .collect();
                assert_eq!(releases, vec![0x3000]);
            },
        );
    }

    #[test]
    fn release_treats_an_already_consumed_token_as_released() {
        with_script(
            Script {
                connect_results: VecDeque::from([Ok(())]),
                release_results: VecDeque::from([Err(IpcError::Data(DataError::NotFound))]),
                ..Script::default()
            },
            |_script| {
                let channel = connected_channel();
                let frame = [0u8; MESSAGE_PAYLOAD_BYTES];
                channel.send_holding(&frame, held_object(0x3000)).unwrap();
                channel.release(0x3000).unwrap();
                assert!(channel.held.borrow().is_empty());
            },
        );
    }

    #[test]
    fn a_disconnected_send_releases_every_held_push() {
        let sends: VecDeque<Result<(), IpcError>> = VecDeque::from([
            Ok(()),
            Ok(()),
            Err(IpcError::Disconnected),
        ]);
        with_script(
            Script {
                connect_results: VecDeque::from([Ok(())]),
                send_results: sends,
                ..Script::default()
            },
            |script| {
                let channel = connected_channel();
                let frame = [0u8; MESSAGE_PAYLOAD_BYTES];
                channel.send_holding(&frame, held_object(0x3000)).unwrap();
                channel.send_holding(&frame, held_object(0x3001)).unwrap();
                assert!(matches!(
                    channel.send_holding(&frame, held_object(0x3002)),
                    Err(IpcError::Disconnected)
                ));
                assert_eq!(
                    events(script),
                    vec![
                        Event::Connect(String::from("svc/one")),
                        Event::Send(frame),
                        Event::Send(frame),
                        Event::Send(frame),
                        Event::Release(0x3002),
                        Event::Release(0x3000),
                        Event::Release(0x3001),
                    ]
                );
            },
        );
    }

    #[test]
    fn a_congested_send_keeps_the_queued_push_and_releases_only_the_new_one() {
        let sends: VecDeque<Result<(), IpcError>> = VecDeque::from([
            Ok(()),
            Err(IpcError::Congested),
            Err(IpcError::Disconnected),
        ]);
        with_script(
            Script {
                connect_results: VecDeque::from([Ok(())]),
                send_results: sends,
                ..Script::default()
            },
            |script| {
                let channel = connected_channel();
                let frame = [0u8; MESSAGE_PAYLOAD_BYTES];
                channel.send_holding(&frame, held_object(0x3000)).unwrap();
                assert!(matches!(
                    channel.send_holding(&frame, held_object(0x3001)),
                    Err(IpcError::Congested)
                ));
                assert!(matches!(
                    channel.send_holding(&frame, held_object(0x3002)),
                    Err(IpcError::Disconnected)
                ));
                assert_eq!(
                    events(script),
                    vec![
                        Event::Connect(String::from("svc/one")),
                        Event::Send(frame),
                        Event::Send(frame),
                        Event::Release(0x3001),
                        Event::Send(frame),
                        Event::Release(0x3002),
                        Event::Release(0x3000),
                    ]
                );
            },
        );
    }
}
