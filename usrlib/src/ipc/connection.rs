use crate::ipc::Channel;
use crate::ipc::{DataObject, Frame, IpcError, Message};
use crate::ipc::transport::{KernelTransport, Transport};
use core::cell::RefCell;
use core::marker::PhantomData;

pub enum Retry {
    Attempts(u32),
    Forever,
}

pub(crate) const RETRY_DELAY_MS: u64 = 100;

pub struct Connection<T: Transport = KernelTransport> {
    transport: RefCell<T>,
    _not_send_sync: PhantomData<*const ()>,
}

impl<T: Transport> Connection<T> {
    pub fn connect(class: &str) -> Result<Self, IpcError> {
        Self::connect_with(class, Retry::Attempts(1))
    }

    pub fn connect_with(class: &str, retry: Retry) -> Result<Self, IpcError> {
        let transport = RefCell::new(T::new());
        attempt(&transport, retry, |transport| {
            connect_class(transport, class)
        })?;
        Ok(Self {
            transport,
            _not_send_sync: PhantomData,
        })
    }

    pub fn connect_path(path: &str) -> Result<Self, IpcError> {
        Self::connect_path_with(path, Retry::Attempts(1))
    }

    pub fn connect_path_with(path: &str, retry: Retry) -> Result<Self, IpcError> {
        let transport = RefCell::new(T::new());
        attempt(&transport, retry, |transport| transport.connect(path))?;
        Ok(Self {
            transport,
            _not_send_sync: PhantomData,
        })
    }

    pub fn call(&self, request: &Frame) -> Result<Message, IpcError> {
        let mut transport = self.transport.borrow_mut();
        transport.send(request)?;
        transport.receive()
    }

    pub fn notify(&self, frame: &Frame) -> Result<(), IpcError> {
        self.transport.borrow_mut().send(frame)
    }

    pub fn attach(&self, payload: &[u8]) -> Result<DataObject<'_>, IpcError> {
        let object = self.transport.borrow_mut().attach(payload)?;
        Ok(DataObject::new(object))
    }

    pub fn subscribe(self, request: &Frame) -> Result<(Channel<T>, Message), IpcError> {
        self.transport.borrow_mut().send(request)?;
        let message = self.transport.borrow_mut().receive()?;
        Ok((Channel::new(self), message))
    }

    pub fn into_channel(self) -> Channel<T> {
        Channel::new(self)
    }

    pub(crate) fn transport(&self) -> &RefCell<T> {
        &self.transport
    }
}

impl<T: Transport> Drop for Connection<T> {
    fn drop(&mut self) {
        self.transport.get_mut().disconnect();
    }
}

fn connect_class<T: Transport>(transport: &mut T, class: &str) -> Result<(), IpcError> {
    for path in transport.list_services(class)? {
        match transport.connect(&path) {
            Ok(()) => return Ok(()),
            Err(IpcError::ServiceNotFound) => continue,
            Err(error) => return Err(error),
        }
    }
    Err(IpcError::ServiceNotFound)
}

pub(crate) fn attempt<T: Transport>(
    transport: &RefCell<T>,
    retry: Retry,
    mut step: impl FnMut(&mut T) -> Result<(), IpcError>,
) -> Result<(), IpcError> {
    match retry {
        Retry::Attempts(count) => {
            let mut last_error = IpcError::ServiceNotFound;
            for index in 0..count {
                let result = step(&mut transport.borrow_mut());
                match result {
                    Ok(()) => return Ok(()),
                    Err(error) => {
                        last_error = error;
                        if index + 1 < count {
                            transport.borrow_mut().sleep(RETRY_DELAY_MS);
                        }
                    }
                }
            }
            Err(last_error)
        }
        Retry::Forever => loop {
            match step(&mut transport.borrow_mut()) {
                Ok(()) => return Ok(()),
                Err(_) => transport.borrow_mut().sleep(RETRY_DELAY_MS),
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::collections::VecDeque;
    use alloc::rc::Rc;
    use alloc::string::String;
    use std::thread_local;
    use system::ipc::MESSAGE_PAYLOAD_BYTES;

    #[derive(Debug, PartialEq, Clone)]
    enum Event {
        Connect(String),
        List(String),
        Send([u8; MESSAGE_PAYLOAD_BYTES]),
        Receive,
        Disconnect,
        Sleep(u64),
    }

    #[derive(Default)]
    struct Script {
        events: Vec<Event>,
        connect_results: VecDeque<Result<(), IpcError>>,
        list_results: VecDeque<Result<Vec<String>, IpcError>>,
        replies: VecDeque<Result<[u8; MESSAGE_PAYLOAD_BYTES], IpcError>>,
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
            let mut script = self.script.borrow_mut();
            script
                .events
                .push(Event::Connect(String::from(path)));
            script
                .connect_results
                .pop_front()
                .unwrap_or(Err(IpcError::ServiceNotFound))
        }

        fn list_services(&mut self, class: &str) -> Result<Vec<String>, IpcError> {
            self.script
                .borrow_mut()
                .events
                .push(Event::List(String::from(class)));
            let mut script = self.script.borrow_mut();
            script
                .list_results
                .pop_front()
                .unwrap_or(Ok(Vec::new()))
        }

        fn send(&mut self, frame: &Frame) -> Result<(), IpcError> {
            self.script.borrow_mut().events.push(Event::Send(*frame));
            Ok(())
        }

        fn receive(&mut self) -> Result<Message, IpcError> {
            self.script.borrow_mut().events.push(Event::Receive);
            let frame = self
                .script
                .borrow_mut()
                .replies
                .pop_front()
                .transpose()?
                .unwrap_or([0u8; MESSAGE_PAYLOAD_BYTES]);
            Ok(Message::new(system::ipc::Message::new(0, &frame)))
        }

        fn receive_future(&mut self) -> Result<crate::handle::UserFutureHandle, IpcError> {
            unimplemented!("the client-side script never parks a receive")
        }

        fn wait_receive(
            &mut self,
            _future: crate::handle::UserFutureHandle,
            _limit: core::time::Duration,
        ) -> Result<crate::ipc::transport::WaitOutcome, IpcError> {
            unimplemented!("the client-side script never races a receive against a timer")
        }

        fn cancel(
            &mut self,
            _future: crate::handle::UserFutureHandle,
        ) -> Result<(), crate::error::CancelError> {
            unimplemented!("the client-side script never cancels a future")
        }

        fn attach(&mut self, _payload: &[u8]) -> Result<crate::handle::UserDataHandle, IpcError> {
            unimplemented!("no scripted test attaches a data object")
        }

        fn disconnect(&mut self) {
            self.script.borrow_mut().events.push(Event::Disconnect);
        }

        fn sleep(&mut self, ms: u64) {
            self.script.borrow_mut().events.push(Event::Sleep(ms));
        }

        fn bind(
            &mut self,
            _name: &str,
        ) -> Result<crate::handle::UserBindingHandle, IpcError> {
            unimplemented!("the client-side script never binds a service")
        }

        fn accept(
            &mut self,
            _binding: crate::handle::UserBindingHandle,
        ) -> Option<crate::handle::UserFutureHandle> {
            unimplemented!("the client-side script never accepts a request")
        }

        fn wait(
            &mut self,
            _future: crate::handle::UserFutureHandle,
        ) -> Result<Message, IpcError> {
            unimplemented!("the client-side script never waits for a request")
        }

        fn send_to(
            &mut self,
            _connection: crate::handle::UserConnectionHandle,
            _frame: &Frame,
        ) -> Result<(), IpcError> {
            unimplemented!("the client-side script never sends to a peer")
        }

        fn attach_to(
            &mut self,
            _connection: crate::handle::UserConnectionHandle,
            _payload: &[u8],
        ) -> Result<crate::handle::UserDataHandle, IpcError> {
            unimplemented!("the client-side script never attaches to a peer")
        }

        fn release(&mut self, _token: u32) -> Result<(), IpcError> {
            unimplemented!("the client-side script never releases a held object")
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

    fn expect_error(result: Result<Connection<Fake>, IpcError>) -> IpcError {
        match result {
            Ok(_) => panic!("the connect must fail"),
            Err(error) => error,
        }
    }

    #[test]
    fn a_single_attempt_that_fails_does_not_wait() {
        with_script(
            Script::default(),
            |script| {
                assert_eq!(
                    expect_error(Connection::<Fake>::connect_path("svc/one")),
                    IpcError::ServiceNotFound
                );
                assert_eq!(events(script), vec![Event::Connect(String::from("svc/one"))]);
            },
        );
    }

    #[test]
    fn a_connect_that_fails_twice_then_succeeds_makes_three_attempts() {
        with_script(
            Script {
                connect_results: VecDeque::from([
                    Err(IpcError::ServiceNotFound),
                    Err(IpcError::ServiceNotFound),
                    Ok(()),
                ]),
                ..Script::default()
            },
            |script| {
                let connection =
                    Connection::<Fake>::connect_path_with("svc/one", Retry::Attempts(3)).unwrap();
                assert_eq!(
                    events(script),
                    vec![
                        Event::Connect(String::from("svc/one")),
                        Event::Sleep(100),
                        Event::Connect(String::from("svc/one")),
                        Event::Sleep(100),
                        Event::Connect(String::from("svc/one")),
                    ]
                );
                drop(connection);
                assert_eq!(events(script).pop(), Some(Event::Disconnect));
            },
        );
    }

    #[test]
    fn the_last_error_answers_when_every_attempt_fails() {
        with_script(
            Script {
                connect_results: VecDeque::from([
                    Err(IpcError::Congested),
                    Err(IpcError::Refused),
                ]),
                ..Script::default()
            },
            |script| {
                assert_eq!(
                    expect_error(Connection::<Fake>::connect_path_with("svc/one", Retry::Attempts(2))),
                    IpcError::Refused
                );
                assert_eq!(
                    events(script),
                    vec![
                        Event::Connect(String::from("svc/one")),
                        Event::Sleep(100),
                        Event::Connect(String::from("svc/one")),
                    ]
                );
            },
        );
    }

    #[test]
    fn class_connect_walks_the_listed_candidates_until_one_answers() {
        with_script(
            Script {
                list_results: VecDeque::from([Ok(vec![
                    String::from("random/stale0"),
                    String::from("random/one0"),
                ])]),
                connect_results: VecDeque::from([
                    Err(IpcError::ServiceNotFound),
                    Ok(()),
                ]),
                ..Script::default()
            },
            |script| {
                let _connection = Connection::<Fake>::connect("random").unwrap();
                assert_eq!(
                    events(script),
                    vec![
                        Event::List(String::from("random")),
                        Event::Connect(String::from("random/stale0")),
                        Event::Connect(String::from("random/one0")),
                    ]
                );
            },
        );
    }

    #[test]
    fn a_class_with_no_candidate_answers_service_not_found() {
        with_script(Script::default(), |script| {
            assert_eq!(
                expect_error(Connection::<Fake>::connect("empty")),
                IpcError::ServiceNotFound
            );
            assert_eq!(
                events(script),
                vec![Event::List(String::from("empty"))]
            );
        });
    }

    #[test]
    fn call_sends_the_request_and_returns_the_reply() {
        with_script(
            Script {
                connect_results: VecDeque::from([Ok(())]),
                replies: VecDeque::from([Ok([7u8; MESSAGE_PAYLOAD_BYTES])]),
                ..Script::default()
            },
            |script| {
                let connection = Connection::<Fake>::connect_path("svc/one").unwrap();
                let request = [3u8; MESSAGE_PAYLOAD_BYTES];
                let reply = connection.call(&request).unwrap();
                assert_eq!(reply.data(), &[7u8; MESSAGE_PAYLOAD_BYTES]);
                assert_eq!(
                    events(script),
                    vec![
                        Event::Connect(String::from("svc/one")),
                        Event::Send(request),
                        Event::Receive,
                    ]
                );
            },
        );
    }

    #[test]
    fn notify_sends_the_frame_and_waits_for_no_reply() {
        with_script(
            Script {
                connect_results: VecDeque::from([Ok(())]),
                ..Script::default()
            },
            |script| {
                let connection = Connection::<Fake>::connect_path("svc/one").unwrap();
                let request = [3u8; MESSAGE_PAYLOAD_BYTES];
                connection.notify(&request).unwrap();
                assert_eq!(
                    events(script),
                    vec![
                        Event::Connect(String::from("svc/one")),
                        Event::Send(request),
                    ]
                );
            },
        );
    }

    #[test]
    fn subscribe_sends_the_request_collects_the_answer_and_hands_over_the_channel() {
        with_script(
            Script {
                connect_results: VecDeque::from([Ok(())]),
                replies: VecDeque::from([Ok([7u8; MESSAGE_PAYLOAD_BYTES])]),
                ..Script::default()
            },
            |script| {
                let connection = Connection::<Fake>::connect_path("svc/one").unwrap();
                let request = [3u8; MESSAGE_PAYLOAD_BYTES];
                let (channel, message) = connection.subscribe(&request).unwrap();
                assert_eq!(message.data(), &[7u8; MESSAGE_PAYLOAD_BYTES]);
                assert_eq!(
                    events(script),
                    vec![
                        Event::Connect(String::from("svc/one")),
                        Event::Send(request),
                        Event::Receive,
                    ]
                );
                drop(channel);
                assert_eq!(events(script).pop(), Some(Event::Disconnect));
            },
        );
    }

    #[test]
    fn a_subscribe_that_gets_no_answer_disconnects_and_answers_the_error() {
        with_script(
            Script {
                connect_results: VecDeque::from([Ok(())]),
                replies: VecDeque::from([Err(IpcError::Disconnected)]),
                ..Script::default()
            },
            |script| {
                let connection = Connection::<Fake>::connect_path("svc/one").unwrap();
                let request = [3u8; MESSAGE_PAYLOAD_BYTES];
                assert!(matches!(
                    connection.subscribe(&request),
                    Err(IpcError::Disconnected)
                ));
                assert_eq!(
                    events(script),
                    vec![
                        Event::Connect(String::from("svc/one")),
                        Event::Send(request),
                        Event::Receive,
                        Event::Disconnect,
                    ]
                );
            },
        );
    }
}
