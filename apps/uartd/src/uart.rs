use riscv_generic::ansi_input::AnsiInput;

pub const RBR: usize = 0;
pub const IER: usize = 1;
pub const LSR: usize = 5;
pub const LSR_DATA_READY: u8 = 0x01;
pub const IER_RX_ENABLED: u8 = 0x01;

pub struct UartInput {
    decoder: AnsiInput,
}

impl UartInput {
    pub const fn new() -> UartInput {
        UartInput {
            decoder: AnsiInput::new(),
        }
    }

    pub fn push(&mut self, byte: u8) -> Option<char> {
        self.decoder.push(byte)
    }

    pub fn pending_escape(&self) -> bool {
        self.decoder.pending_escape()
    }

    pub fn resolve_escape(&mut self) -> Option<char> {
        self.decoder.take_pending_escape()
    }
}

impl Default for UartInput {
    fn default() -> Self {
        UartInput::new()
    }
}

#[cfg(test)]
mod tests {
    use super::UartInput;
    use input_protocol::wire::{
        is_arrow_sentinel, KEY_ARROW_DOWN, KEY_ARROW_LEFT, KEY_ARROW_RIGHT, KEY_ARROW_UP,
        KEY_ESCAPE,
    };

    #[test]
    fn plain_bytes_and_the_enter_and_backspace_pair_decode_directly() {
        let mut input = UartInput::new();
        assert_eq!(input.push(b'h'), Some('h'));
        assert_eq!(input.push(b'\r'), Some('\n'));
        assert_eq!(input.push(b'\n'), Some('\n'));
        assert_eq!(input.push(0x08), Some('\u{8}'));
        assert_eq!(input.push(0x7f), Some('\u{8}'));
        assert_eq!(input.push(0x03), Some('\x03'));
    }

    #[test]
    fn an_arrow_sequence_decodes_to_its_sentinel_without_a_character_per_byte() {
        let mut input = UartInput::new();
        assert_eq!(input.push(0x1b), None);
        assert_eq!(input.push(b'['), None);
        assert_eq!(input.push(b'A'), Some(KEY_ARROW_UP));
        assert_eq!(input.push(0x1b), None);
        assert_eq!(input.push(b'['), None);
        assert_eq!(input.push(b'B'), Some(KEY_ARROW_DOWN));
        assert_eq!(input.push(0x1b), None);
        assert_eq!(input.push(b'['), None);
        assert_eq!(input.push(b'C'), Some(KEY_ARROW_RIGHT));
        assert_eq!(input.push(0x1b), None);
        assert_eq!(input.push(b'['), None);
        assert_eq!(input.push(b'D'), Some(KEY_ARROW_LEFT));
    }

    #[test]
    fn a_lone_escape_stays_pending_until_the_owner_resolves_it() {
        let mut input = UartInput::new();
        assert_eq!(input.push(0x1b), None);
        assert!(input.pending_escape());
        assert_eq!(input.resolve_escape(), Some(KEY_ESCAPE));
        assert!(!input.pending_escape());
        assert_eq!(input.resolve_escape(), None);
    }

    #[test]
    fn resolving_an_escape_mid_sequence_is_the_owners_choice_and_the_decoder_follows() {
        let mut input = UartInput::new();
        assert_eq!(input.push(0x1b), None);
        assert_eq!(input.resolve_escape(), Some(KEY_ESCAPE));
        assert_eq!(input.push(b'['), Some('['));
        assert_eq!(input.push(b'A'), Some('A'));
        assert!(!is_arrow_sentinel('A'));
    }
}
