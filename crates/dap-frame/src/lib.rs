#![no_std]

use core::error::Error;
use core::fmt;

pub const FRAME_MAGIC: u8 = 0xda;
pub const HEADER_LEN: usize = 3;
pub const MAX_FRAME_LEN: usize = 4096;

const MAX_REJECTS: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameError {
    FrameTooLarge(usize),
    Garbage,
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FrameError::FrameTooLarge(n) => write!(f, "frame length exceeds limit: {n}"),
            FrameError::Garbage => write!(f, "unable to synchronize frame magic"),
        }
    }
}

impl Error for FrameError {}

pub fn encode_header(len: usize) -> Result<[u8; HEADER_LEN], FrameError> {
    if len > MAX_FRAME_LEN {
        return Err(FrameError::FrameTooLarge(len));
    }
    Ok([FRAME_MAGIC, (len & 0xff) as u8, (len >> 8) as u8])
}

pub fn decode_len(bytes: [u8; 2]) -> usize {
    u16::from_le_bytes(bytes) as usize
}

enum RxState {
    Magic,
    LenLo,
    LenHi { lo: u8 },
    Payload { left: usize },
}

pub struct Deframer<const N: usize> {
    buf: [u8; N],
    fill: usize,
    state: RxState,
    rejects: usize,
}

impl<const N: usize> Deframer<N> {
    pub const fn new() -> Self {
        Self {
            buf: [0; N],
            fill: 0,
            state: RxState::Magic,
            rejects: 0,
        }
    }

    pub fn reset(&mut self) {
        self.fill = 0;
        self.state = RxState::Magic;
        self.rejects = 0;
    }

    pub fn feed(&mut self, byte: u8) -> Result<Option<&[u8]>, FrameError> {
        match self.state {
            RxState::Magic => {
                if byte == FRAME_MAGIC {
                    self.state = RxState::LenLo;
                } else {
                    self.rejects += 1;
                    if self.rejects > MAX_REJECTS {
                        self.reset();
                        return Err(FrameError::Garbage);
                    }
                }
                Ok(None)
            }
            RxState::LenLo => {
                self.state = RxState::LenHi { lo: byte };
                Ok(None)
            }
            RxState::LenHi { lo } => {
                let len = decode_len([lo, byte]);
                if len > N {
                    self.reset();
                    return Err(FrameError::FrameTooLarge(len));
                }
                self.fill = 0;
                self.rejects = 0;
                if len == 0 {
                    self.state = RxState::Magic;
                    return Ok(Some(&self.buf[..0]));
                }
                self.state = RxState::Payload { left: len };
                Ok(None)
            }
            RxState::Payload { left } => {
                self.buf[self.fill] = byte;
                self.fill += 1;
                if left == 1 {
                    let n = self.fill;
                    self.state = RxState::Magic;
                    self.rejects = 0;
                    Ok(Some(&self.buf[..n]))
                } else {
                    self.state = RxState::Payload { left: left - 1 };
                    Ok(None)
                }
            }
        }
    }
}

impl<const N: usize> Default for Deframer<N> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::Deframer;
    use super::FRAME_MAGIC;
    use super::FrameError;
    use super::MAX_FRAME_LEN;
    use super::MAX_REJECTS;
    use super::decode_len;
    use super::encode_header;

    fn feed_all<'a, const N: usize>(
        deframer: &'a mut Deframer<N>,
        bytes: &[u8],
    ) -> Result<Option<&'a [u8]>, FrameError> {
        let (&last, prefix) = bytes.split_last().expect("non-empty input");
        for &b in prefix {
            assert_eq!(deframer.feed(b)?, None);
        }
        deframer.feed(last)
    }

    #[test]
    fn encode_and_decode_header() {
        let hdr = encode_header(0x0123).unwrap();
        assert_eq!(hdr, [FRAME_MAGIC, 0x23, 0x01]);
        assert_eq!(decode_len([hdr[1], hdr[2]]), 0x0123);

        assert!(encode_header(0).is_ok());
        assert!(encode_header(MAX_FRAME_LEN).is_ok());
        assert_eq!(
            encode_header(MAX_FRAME_LEN + 1),
            Err(FrameError::FrameTooLarge(MAX_FRAME_LEN + 1))
        );
    }

    #[test]
    fn deframe_valid_and_back_to_back_frames() {
        let mut deframer = Deframer::<64>::new();
        let frame1 = [FRAME_MAGIC, 0x03, 0x00, 0x01, 0x02, 0x03];
        assert_eq!(
            feed_all(&mut deframer, &frame1).unwrap(),
            Some([0x01, 0x02, 0x03].as_slice())
        );

        let frame2 = [FRAME_MAGIC, 0x01, 0x00, 0xfe];
        assert_eq!(
            feed_all(&mut deframer, &frame2).unwrap(),
            Some([0xfe].as_slice())
        );
    }

    #[test]
    fn deframe_skips_leading_noise_and_rejects_garbage() {
        let mut deframer = Deframer::<32>::new();
        for _ in 0..10 {
            assert_eq!(deframer.feed(0x00).unwrap(), None);
        }
        let frame = [FRAME_MAGIC, 0x02, 0x00, 0xaa, 0xbb];
        assert_eq!(
            feed_all(&mut deframer, &frame).unwrap(),
            Some([0xaa, 0xbb].as_slice())
        );

        for _ in 0..MAX_REJECTS {
            assert_eq!(deframer.feed(0x55).unwrap(), None);
        }
        assert_eq!(deframer.feed(0x55), Err(FrameError::Garbage));
    }

    #[test]
    fn deframe_zero_length_and_oversized_frames() {
        let mut deframer = Deframer::<4>::new();
        assert_eq!(
            feed_all(&mut deframer, &[FRAME_MAGIC, 0x00, 0x00]).unwrap(),
            Some([].as_slice())
        );

        assert_eq!(
            feed_all(&mut deframer, &[FRAME_MAGIC, 0x05, 0x00]),
            Err(FrameError::FrameTooLarge(5))
        );

        // Recovers cleanly after an oversized frame error.
        assert_eq!(
            feed_all(&mut deframer, &[FRAME_MAGIC, 0x01, 0x00, 0x42]).unwrap(),
            Some([0x42].as_slice())
        );
    }

    #[test]
    fn reset_clears_partial_frame() {
        let mut deframer = Deframer::<16>::new();
        assert_eq!(deframer.feed(FRAME_MAGIC).unwrap(), None);
        assert_eq!(deframer.feed(0x04).unwrap(), None);
        assert_eq!(deframer.feed(0x00).unwrap(), None);
        assert_eq!(deframer.feed(0x11).unwrap(), None);

        deframer.reset();
        assert_eq!(
            feed_all(&mut deframer, &[FRAME_MAGIC, 0x01, 0x00, 0x99]).unwrap(),
            Some([0x99].as_slice())
        );
    }
}
