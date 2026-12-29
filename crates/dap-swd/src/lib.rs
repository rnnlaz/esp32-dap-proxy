#![no_std]

pub mod dp;
pub mod io;
pub mod swd;

use core::error::Error;
use core::fmt;

pub use io::Io;
pub use swd::Swd;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportError {
    Wait,
    Fault,
    Unknown(u8),
    Parity,
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TransportError::Wait => write!(f, "target responded with WAIT"),
            TransportError::Fault => write!(f, "target responded with FAULT"),
            TransportError::Unknown(ack) => write!(f, "unexpected SWD ACK: 0x{ack:02x}"),
            TransportError::Parity => write!(f, "SWD data parity mismatch"),
        }
    }
}

impl Error for TransportError {}

pub trait Transport {
    fn init(&mut self) -> Result<(), TransportError>;

    fn swj_sequence(&mut self, count: u8, data: &[u8]) -> Result<(), TransportError>;
    fn swj_pins(&mut self, pin_out: u8, pin_sel: u8, wait_ms: u32) -> Result<u8, TransportError>;

    fn read_dp(&mut self, addr: u8) -> Result<u32, TransportError>;
    fn write_dp(&mut self, addr: u8, val: u32) -> Result<(), TransportError>;

    fn read_ap(&mut self, select: u8, addr: u8) -> Result<u32, TransportError>;
    fn write_ap(&mut self, select: u8, addr: u8, data: u32) -> Result<(), TransportError>;
}
