use alloc::boxed::Box;
use core::any::Any;
use crate::future::{CancelClass, Future, FutureReport};
use crate::ipc::errors::IpcReceiveError;
use crate::task::TaskHandle;
use system::error::ErrorCode;
use system::ipc::Message;

pub(crate) struct IpcMessageFuture {
    message: Option<Message>,
    error: Option<IpcReceiveError>,
    cancelled: bool,
    owner: TaskHandle,
}

impl IpcMessageFuture {
    pub(crate) fn owned_by(owner: TaskHandle) -> Self {
        Self { message: None, error: None, cancelled: false, owner }
    }

    pub(crate) fn with_message(owner: TaskHandle, message: Message) -> Self {
        Self { message: Some(message), error: None, cancelled: false, owner }
    }

    pub(crate) fn with_error(owner: TaskHandle, error: IpcReceiveError) -> Self {
        Self { message: None, error: Some(error), cancelled: false, owner }
    }

    pub(crate) fn complete(&mut self, message: Message) {
        self.message = Some(message);
    }

    pub(crate) fn result(&self) -> Result<Message, IpcReceiveError> {
        if let Some(err) = self.error {
            return Err(err);
        }
        self.message.ok_or(IpcReceiveError::NoMessagesAvailable)
    }
}

impl Future for IpcMessageFuture {
    fn is_completed(&self) -> bool {
        self.message.is_some() || self.error.is_some() || self.cancelled
    }

    fn owner(&self) -> TaskHandle {
        self.owner
    }

    fn accept_message(&mut self, message: Message) {
        self.complete(message);
    }

    fn cancel_class(&self) -> CancelClass {
        CancelClass::Parked
    }

    fn cancel(&mut self) {
        self.cancelled = true;
    }

    fn report(&self) -> FutureReport {
        if self.cancelled {
            return FutureReport::Failed(ErrorCode::FutureCancelled);
        }
        match self.result() {
            Ok(message) => FutureReport::Message(message),
            Err(error) => FutureReport::Failed(ErrorCode::from(error)),
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any + Send + Sync> {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::future::FutureReport;
    use system::ipc::MESSAGE_PAYLOAD_BYTES;

    fn owner() -> TaskHandle {
        TaskHandle::new(3, 0)
    }

    #[test]
    fn a_message_future_with_a_message_reports_the_message() {
        let message = Message::new(7, &[0xA5; MESSAGE_PAYLOAD_BYTES]);
        let future = IpcMessageFuture::with_message(owner(), message);
        assert_eq!(future.report(), FutureReport::Message(message));
    }

    #[test]
    fn a_message_future_with_an_error_reports_the_mapped_code() {
        let future = IpcMessageFuture::with_error(owner(), IpcReceiveError::ConnectionNotFound);
        assert_eq!(future.report(), FutureReport::Failed(ErrorCode::IpcReceiveConnectionNotFound));
    }

    #[test]
    fn an_unfilled_message_future_reports_no_messages() {
        let future = IpcMessageFuture::owned_by(owner());
        assert_eq!(future.report(), FutureReport::Failed(ErrorCode::IpcReceiveNoMessagesAvailable));
    }

    #[test]
    fn a_cancelled_message_future_answers_the_parked_class_and_reports_future_cancelled() {
        let mut future = IpcMessageFuture::owned_by(owner());
        assert_eq!(future.cancel_class(), CancelClass::Parked);
        future.cancel();
        assert!(future.is_completed());
        assert_eq!(future.report(), FutureReport::Failed(ErrorCode::FutureCancelled));
    }

    #[test]
    fn cancellation_answers_before_a_stamped_message() {
        let message = Message::new(7, &[0xA5; MESSAGE_PAYLOAD_BYTES]);
        let mut future = IpcMessageFuture::with_message(owner(), message);
        future.cancel();
        assert_eq!(future.report(), FutureReport::Failed(ErrorCode::FutureCancelled));
    }
}
