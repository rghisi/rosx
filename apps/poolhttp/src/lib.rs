#![cfg_attr(not(test), no_std)]

extern crate alloc;

use alloc::collections::VecDeque;
use tcp_protocol::client::TcpClientError;

pub fn share_should_continue(error: &TcpClientError) -> bool {
    !matches!(error, TcpClientError::Transport)
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Handoff {
    pub conn: u32,
    pub ticket: u32,
}

pub struct HandoffQueue {
    entries: VecDeque<Handoff>,
}

impl HandoffQueue {
    pub const fn new() -> Self {
        Self {
            entries: VecDeque::new(),
        }
    }

    pub fn push(&mut self, handoff: Handoff) {
        self.entries.push_back(handoff);
    }

    pub fn pop(&mut self) -> Option<Handoff> {
        self.entries.pop_front()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handoffs_keep_fifo_order() {
        let mut queue = HandoffQueue::new();
        queue.push(Handoff {
            conn: 1,
            ticket: 10,
        });
        queue.push(Handoff {
            conn: 2,
            ticket: 20,
        });
        assert_eq!(
            queue.pop(),
            Some(Handoff {
                conn: 1,
                ticket: 10
            })
        );
        assert_eq!(
            queue.pop(),
            Some(Handoff {
                conn: 2,
                ticket: 20
            })
        );
        assert_eq!(queue.pop(), None);
    }

    #[test]
    fn an_empty_queue_has_no_handoff() {
        assert_eq!(HandoffQueue::new().pop(), None);
    }

    #[test]
    fn share_errors_continue_except_for_transport() {
        let continuing = [
            TcpClientError::NoService,
            TcpClientError::NotConfigured,
            TcpClientError::TooManyConnections,
            TcpClientError::BadConnection,
            TcpClientError::Busy,
            TcpClientError::Oversize,
            TcpClientError::Protocol,
            TcpClientError::PortInUse,
            TcpClientError::Local,
            TcpClientError::Reset,
            TcpClientError::Timeout,
            TcpClientError::Refused,
            TcpClientError::Unreachable,
        ];
        for error in continuing {
            assert!(share_should_continue(&error), "{error:?} stopped the server");
        }
        assert!(!share_should_continue(&TcpClientError::Transport));
    }
}
