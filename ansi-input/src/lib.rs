#![cfg_attr(not(test), no_std)]

use input_protocol::wire::{KEY_ARROW_DOWN, KEY_ARROW_LEFT, KEY_ARROW_RIGHT, KEY_ARROW_UP, KEY_ESCAPE};

const BYTE_CR: u8 = b'\r';
const BYTE_LF: u8 = b'\n';
const BYTE_BS: u8 = 0x08;
const BYTE_DEL: u8 = 0x7F;
const BYTE_ESC: u8 = 0x1B;
const BYTE_CSI: u8 = b'[';

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum State {
    Normal,
    Escape,
    Csi,
    Ss3,
}

#[derive(Debug, Clone)]
pub struct AnsiInput {
    state: State,
}

impl AnsiInput {
    pub const fn new() -> AnsiInput {
        AnsiInput { state: State::Normal }
    }

    pub fn push(&mut self, byte: u8) -> Option<char> {
        match self.state {
            State::Normal => self.normal(byte),
            State::Escape => self.escape(byte),
            State::Csi => self.csi(byte),
            State::Ss3 => self.ss3(byte),
        }
    }

    pub fn pending_escape(&self) -> bool {
        self.state == State::Escape
    }

    pub fn take_pending_escape(&mut self) -> Option<char> {
        if self.state == State::Escape {
            self.state = State::Normal;
            return Some(KEY_ESCAPE);
        }
        None
    }

    fn normal(&mut self, byte: u8) -> Option<char> {
        match byte {
            BYTE_CR | BYTE_LF => Some('\n'),
            BYTE_BS | BYTE_DEL => Some('\u{8}'),
            BYTE_ESC => {
                self.state = State::Escape;
                None
            }
            byte if byte < 0x80 => Some(byte as char),
            _ => None,
        }
    }

    fn escape(&mut self, byte: u8) -> Option<char> {
        match byte {
            BYTE_CSI => {
                self.state = State::Csi;
                None
            }
            b'O' => {
                self.state = State::Ss3;
                None
            }
            BYTE_ESC => None,
            _ => {
                self.state = State::Normal;
                self.normal(byte)
            }
        }
    }

    fn csi(&mut self, byte: u8) -> Option<char> {
        match byte {
            0x40..=0x7E => {
                self.state = State::Normal;
                match byte {
                    b'A' => Some(KEY_ARROW_UP),
                    b'B' => Some(KEY_ARROW_DOWN),
                    b'C' => Some(KEY_ARROW_RIGHT),
                    b'D' => Some(KEY_ARROW_LEFT),
                    _ => None,
                }
            }
            0x20..=0x3F => None,
            _ => {
                self.state = State::Normal;
                self.normal(byte)
            }
        }
    }

    fn ss3(&mut self, byte: u8) -> Option<char> {
        self.state = State::Normal;
        match byte {
            b'A' => Some(KEY_ARROW_UP),
            b'B' => Some(KEY_ARROW_DOWN),
            b'C' => Some(KEY_ARROW_RIGHT),
            b'D' => Some(KEY_ARROW_LEFT),
            _ => None,
        }
    }
}

impl Default for AnsiInput {
    fn default() -> AnsiInput {
        AnsiInput::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(bytes: &[u8]) -> Vec<char> {
        let mut decoder = AnsiInput::new();
        bytes.iter().map(|&byte| decoder.push(byte)).flatten().collect()
    }

    #[test]
    fn enter_and_backspace_obey_the_decoder_contract() {
        assert_eq!(decode(b"\r"), vec!['\n']);
        assert_eq!(decode(b"\n"), vec!['\n']);
        assert_eq!(decode(&[BYTE_BS]), vec!['\u{8}']);
        assert_eq!(decode(&[BYTE_DEL]), vec!['\u{8}']);
    }

    #[test]
    fn printable_and_control_bytes_pass_through() {
        assert_eq!(decode(b"a"), vec!['a']);
        assert_eq!(decode(&[0x03]), vec!['\u{3}']);
        assert_eq!(decode(b"hi\n"), vec!['h', 'i', '\n']);
        assert_eq!(decode(&[0x80]), Vec::<char>::new());
    }

    #[test]
    fn the_four_csi_sequences_become_the_arrow_sentinels() {
        assert_eq!(decode(b"\x1b[A"), vec![KEY_ARROW_UP]);
        assert_eq!(decode(b"\x1b[B"), vec![KEY_ARROW_DOWN]);
        assert_eq!(decode(b"\x1b[C"), vec![KEY_ARROW_RIGHT]);
        assert_eq!(decode(b"\x1b[D"), vec![KEY_ARROW_LEFT]);
    }

    #[test]
    fn an_unknown_csi_sequence_is_swallowed() {
        assert_eq!(decode(b"\x1b[Z"), Vec::<char>::new());
        assert_eq!(decode(b"a\x1b[zb"), vec!['a', 'b']);
    }

    #[test]
    fn a_csi_sequence_with_parameters_keeps_its_state_until_the_final_byte() {
        assert_eq!(decode(b"\x1b[3~"), Vec::<char>::new());
        assert_eq!(decode(b"\x1b[1;5C"), vec![KEY_ARROW_RIGHT]);
        assert_eq!(decode(b"x\x1b[20~y"), vec!['x', 'y']);
    }

    #[test]
    fn the_ss3_sequences_become_the_arrow_sentinels() {
        assert_eq!(decode(b"\x1bOA"), vec![KEY_ARROW_UP]);
        assert_eq!(decode(b"\x1bOB"), vec![KEY_ARROW_DOWN]);
        assert_eq!(decode(b"\x1bOC"), vec![KEY_ARROW_RIGHT]);
        assert_eq!(decode(b"\x1bOD"), vec![KEY_ARROW_LEFT]);
        assert_eq!(decode(b"\x1bOZ"), Vec::<char>::new());
    }

    #[test]
    fn a_lone_escape_stays_pending_until_the_owner_resolves_it() {
        let mut decoder = AnsiInput::new();
        assert_eq!(decoder.push(BYTE_ESC), None);
        assert!(decoder.pending_escape());
        assert_eq!(decoder.take_pending_escape(), Some(KEY_ESCAPE));
        assert!(!decoder.pending_escape());
        assert_eq!(decoder.take_pending_escape(), None);
    }

    #[test]
    fn an_unknown_sequence_drops_the_escape_and_decodes_the_key() {
        let mut decoder = AnsiInput::new();
        assert_eq!(decoder.push(BYTE_ESC), None);
        assert_eq!(decoder.push(b'a'), Some('a'));
        assert!(!decoder.pending_escape());
        assert_eq!(decode(b"\x1b\n"), vec!['\n']);
    }

    #[test]
    fn a_lone_escape_followed_by_another_escape_restarts_the_sequence() {
        let mut decoder = AnsiInput::new();
        assert_eq!(decoder.push(BYTE_ESC), None);
        assert_eq!(decoder.push(BYTE_ESC), None);
        assert!(decoder.pending_escape());
        assert_eq!(decoder.push(b'['), None);
        assert_eq!(decoder.push(b'A'), Some(KEY_ARROW_UP));
    }
}
