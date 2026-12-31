#![cfg_attr(not(test), no_std)]

#[cfg(test)]
extern crate std as core;

pub const COUNT_CHUNK_BYTES: usize = 4096;

#[derive(Debug, Copy, Clone)]
pub struct Checksum(u32);

impl Checksum {
    pub fn new() -> Checksum {
        Checksum(2_166_136_261)
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0 ^ u32::from(byte)).wrapping_mul(16_777_619);
        }
    }

    pub fn value(&self) -> u32 {
        self.0
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Counts {
    pub lines: usize,
    pub words: usize,
    pub bytes: usize,
}

#[derive(Debug, Copy, Clone)]
pub struct Counter {
    lines: usize,
    words: usize,
    bytes: usize,
    in_word: bool,
}

impl Counter {
    pub fn new() -> Self {
        Self {
            lines: 0,
            words: 0,
            bytes: 0,
            in_word: false,
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.bytes += 1;
            if byte == b'\n' {
                self.lines += 1;
            }
            if is_space(byte) {
                self.in_word = false;
            } else if !self.in_word {
                self.in_word = true;
                self.words += 1;
            }
        }
    }

    pub fn counts(&self) -> Counts {
        Counts {
            lines: self.lines,
            words: self.words,
            bytes: self.bytes,
        }
    }
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts_of(chunks: &[&[u8]]) -> Counts {
        let mut counter = Counter::new();
        for chunk in chunks {
            counter.feed(chunk);
        }
        counter.counts()
    }

    #[test]
    fn empty_input_counts_nothing() {
        let zero = Counts {
            lines: 0,
            words: 0,
            bytes: 0,
        };
        assert_eq!(counts_of(&[]), zero);
        assert_eq!(counts_of(&[b""]), zero);
    }

    #[test]
    fn a_line_counts_as_one_line_one_word() {
        assert_eq!(
            counts_of(&[b"a\n"]),
            Counts {
                lines: 1,
                words: 1,
                bytes: 2
            }
        );
    }

    #[test]
    fn words_split_on_runs_of_whitespace() {
        assert_eq!(
            counts_of(&[b"hello  world\nfoo\tbar\r\n"]),
            Counts {
                lines: 2,
                words: 4,
                bytes: 22
            }
        );
    }

    #[test]
    fn a_missing_final_newline_still_counts_its_word() {
        assert_eq!(
            counts_of(&[b"abc"]),
            Counts {
                lines: 0,
                words: 1,
                bytes: 3
            }
        );
    }

    #[test]
    fn a_word_split_across_chunks_counts_once() {
        assert_eq!(
            counts_of(&[b"ab", b" cd", b"ef\n"]),
            Counts {
                lines: 1,
                words: 2,
                bytes: 8
            }
        );
    }

    #[test]
    fn invalid_utf8_counts_as_bytes_only() {
        assert_eq!(
            counts_of(&[&[0xff, b'a', 0xfe, b'\n']]),
            Counts {
                lines: 1,
                words: 1,
                bytes: 4
            }
        );
    }

    #[test]
    fn checksum_is_fnv1a_across_chunks() {
        let mut checksum = Checksum::new();
        checksum.feed(b"a");
        checksum.feed(b"bc");
        assert_eq!(checksum.value(), 0x1a47e90b);
    }
}
