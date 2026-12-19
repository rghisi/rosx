use alloc::boxed::Box;

pub const BUFFER_BYTES: usize = 8192;

pub struct RingBuffer {
    bytes: Box<[u8; BUFFER_BYTES]>,
    head: usize,
    len: usize,
}

impl RingBuffer {
    pub fn new() -> RingBuffer {
        RingBuffer {
            bytes: Box::new([0; BUFFER_BYTES]),
            head: 0,
            len: 0,
        }
    }

    pub fn free(&self) -> usize {
        BUFFER_BYTES - self.len
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn push(&mut self, data: &[u8]) -> usize {
        let accepted = data.len().min(self.free());
        for (index, byte) in data[..accepted].iter().enumerate() {
            let at = (self.head + self.len + index) % BUFFER_BYTES;
            self.bytes[at] = *byte;
        }
        self.len += accepted;
        accepted
    }

    pub fn consume(&mut self, count: usize) {
        let consumed = count.min(self.len);
        self.head = (self.head + consumed) % BUFFER_BYTES;
        self.len -= consumed;
    }

    pub fn pop(&mut self, out: &mut [u8]) -> usize {
        let taken = out.len().min(self.len);
        for index in 0..taken {
            out[index] = self.bytes[(self.head + index) % BUFFER_BYTES];
        }
        self.consume(taken);
        taken
    }

    pub fn copy_front(&self, count: usize, out: &mut [u8]) -> usize {
        let copied = count.min(self.len).min(out.len());
        for index in 0..copied {
            out[index] = self.bytes[(self.head + index) % BUFFER_BYTES];
        }
        copied
    }

    pub fn copy_range(&self, offset: usize, count: usize, out: &mut [u8]) -> usize {
        let start = offset.min(self.len);
        let copied = count.min(self.len - start).min(out.len());
        for index in 0..copied {
            out[index] = self.bytes[(self.head + start + index) % BUFFER_BYTES];
        }
        copied
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn push_pop_round_trips_across_the_wrap() {
        let mut buffer = RingBuffer::new();
        assert_eq!(buffer.free(), BUFFER_BYTES);
        let head_fill = vec![7u8; BUFFER_BYTES - 4];
        assert_eq!(buffer.push(&head_fill), BUFFER_BYTES - 4);
        let tail = vec![9u8; 100];
        assert_eq!(buffer.push(&tail), 4);
        assert_eq!(buffer.free(), 0);
        let mut head_out = vec![0u8; BUFFER_BYTES - 4];
        assert_eq!(buffer.pop(&mut head_out), BUFFER_BYTES - 4);
        assert_eq!(head_out, head_fill);
        let mut tail_out = [0u8; 4];
        assert_eq!(buffer.pop(&mut tail_out), 4);
        assert_eq!(tail_out, [9, 9, 9, 9]);
        assert!(buffer.is_empty());
    }

    #[test]
    fn push_beyond_the_space_returns_the_accepted_count() {
        let mut buffer = RingBuffer::new();
        let all = vec![1u8; BUFFER_BYTES + 10];
        assert_eq!(buffer.push(&all), BUFFER_BYTES);
        assert_eq!(buffer.push(&all), 0);
    }

    #[test]
    fn consume_frees_space_and_moves_the_read_head() {
        let mut buffer = RingBuffer::new();
        let fill = vec![1u8; BUFFER_BYTES - 2];
        assert_eq!(buffer.push(&fill), BUFFER_BYTES - 2);
        buffer.consume(BUFFER_BYTES - 2);
        assert_eq!(buffer.free(), BUFFER_BYTES);
        assert_eq!(buffer.push(&[6, 7, 8, 9]), 4);
        let mut out = [0u8; 4];
        assert_eq!(buffer.pop(&mut out), 4);
        assert_eq!(out, [6, 7, 8, 9]);
        assert!(buffer.is_empty());
    }

    #[test]
    fn copy_front_and_copy_range_read_without_consuming() {
        let mut buffer = RingBuffer::new();
        buffer.push(&vec![3u8; BUFFER_BYTES - 2]);
        buffer.push(&[1, 2]);
        let mut front = [0u8; 4];
        assert_eq!(buffer.copy_front(4, &mut front), 4);
        assert_eq!(front, [3, 3, 3, 3]);
        let mut wrapped = [0u8; 4];
        assert_eq!(buffer.copy_range(BUFFER_BYTES - 4, 4, &mut wrapped), 4);
        assert_eq!(wrapped, [3, 3, 1, 2]);
        assert_eq!(buffer.len(), BUFFER_BYTES);
    }
}
