use crate::Transport;
use crate::TransportError;
use crate::dp::DP_RDBUFF;
use crate::io::Io;

const JTAG_TO_SWD_SEQ: u32 = 0xe79e;
const ACK_OK: u8 = 0b001;
const ACK_WAIT: u8 = 0b010;
const ACK_FAULT: u8 = 0b100;
const PIN_NRESET: u8 = 0x80;

pub struct Swd<I: Io> {
    io: I,
    driving: bool,
    last_pins: u8,
}

fn odd_parity(value: u32) -> bool {
    (value.count_ones() & 1) != 0
}

impl<I: Io> Swd<I> {
    pub fn new(io: I) -> Self {
        Self {
            io,
            driving: true,
            last_pins: PIN_NRESET,
        }
    }

    fn make_request(apndp: bool, rnw: bool, addr: u8) -> u8 {
        let start = 1u8;
        let apndp_bit = (apndp as u8) << 1;
        let rnw_bit = (rnw as u8) << 2;
        let addr_bits = ((addr >> 2) & 0x03) << 3;
        let payload = apndp_bit | rnw_bit | addr_bits;
        let parity_bit = (odd_parity(payload as u32) as u8) << 5;
        let stop = 0u8 << 6;
        let park = 1u8 << 7;

        start | payload | parity_bit | stop | park
    }

    fn idle(&mut self) {
        self.io.write_u32(0x00, 8);
    }

    fn turnaround(&mut self) {
        if self.driving {
            self.io.set_data_input();
            self.io.clock_cycle();
            self.driving = false;
        } else {
            self.io.clock_cycle();
            self.io.set_data_output();
            self.driving = true;
        }
    }

    fn transfer(
        &mut self,
        apndp: bool,
        rnw: bool,
        addr: u8,
        value: Option<u32>,
    ) -> Result<u32, TransportError> {
        let request = Self::make_request(apndp, rnw, addr);
        self.io.write_u32(request as u32, 8);

        self.turnaround();

        let ack = self.io.read_u32(3) as u8;
        match ack {
            ACK_OK => {}
            ACK_WAIT => {
                self.turnaround();
                self.idle();
                return Err(TransportError::Wait);
            }
            ACK_FAULT => {
                self.turnaround();
                self.idle();
                return Err(TransportError::Fault);
            }
            _ => {
                self.turnaround();
                self.idle();
                return Err(TransportError::Unknown(ack));
            }
        }

        let data = if rnw {
            let data = self.io.read_u32(32);
            let parity = self.io.read_bit();

            self.turnaround();

            if parity != odd_parity(data) {
                return Err(TransportError::Parity);
            }

            data
        } else {
            self.turnaround();

            let data = value.unwrap_or(0);
            self.io.write_u32(data, 32);
            self.io.write_bit(odd_parity(data));

            data
        };

        self.idle();

        Ok(data)
    }

    fn read_rdbuff(&mut self) -> Result<u32, TransportError> {
        self.read_dp(DP_RDBUFF)
    }
}

impl<I: Io> Transport for Swd<I> {
    fn init(&mut self) -> Result<(), TransportError> {
        self.io.line_reset();
        self.io.write_u32(JTAG_TO_SWD_SEQ, 16);
        self.io.line_reset();
        self.idle();

        self.driving = true;
        Ok(())
    }

    fn swj_sequence(&mut self, count: u8, data: &[u8]) -> Result<(), TransportError> {
        if !self.driving {
            self.io.set_data_output();
            self.driving = true;
        }
        // Per CMSIS-DAP spec, a bit count of 0 encodes 256 bits.
        let bits = if count == 0 { 256 } else { count as usize };
        let n = bits.min(data.len() * 8);
        for i in 0..n {
            self.io.write_bit((data[i / 8] >> (i % 8)) & 1 != 0);
        }
        Ok(())
    }

    fn swj_pins(&mut self, pin_out: u8, pin_sel: u8, _wait_ms: u32) -> Result<u8, TransportError> {
        if pin_sel & PIN_NRESET != 0 {
            self.io.set_reset(pin_out & PIN_NRESET != 0);
            self.last_pins = (self.last_pins & !PIN_NRESET) | (pin_out & PIN_NRESET);
        }
        Ok(self.last_pins)
    }

    fn read_dp(&mut self, addr: u8) -> Result<u32, TransportError> {
        self.transfer(false, true, addr, None)
    }

    fn write_dp(&mut self, addr: u8, val: u32) -> Result<(), TransportError> {
        self.transfer(false, false, addr, Some(val))?;
        Ok(())
    }

    fn read_ap(&mut self, _select: u8, addr: u8) -> Result<u32, TransportError> {
        self.transfer(true, true, addr, None)?;
        self.read_rdbuff()
    }

    fn write_ap(&mut self, _select: u8, addr: u8, data: u32) -> Result<(), TransportError> {
        self.transfer(true, false, addr, Some(data))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::collections::VecDeque;
    use std::vec::Vec;

    use super::ACK_FAULT;
    use super::ACK_OK;
    use super::ACK_WAIT;
    use super::PIN_NRESET;
    use super::Swd;
    use crate::Transport;
    use crate::TransportError;
    use crate::dp::DP_DPIDR;
    use crate::io::Io;

    struct MockIo {
        tx_bits: Vec<bool>,
        rx_bits: VecDeque<bool>,
        data_out: bool,
        reset_states: Vec<bool>,
        output_mode: bool,
    }

    impl MockIo {
        fn new() -> Self {
            Self {
                tx_bits: Vec::new(),
                rx_bits: VecDeque::new(),
                data_out: false,
                reset_states: Vec::new(),
                output_mode: true,
            }
        }

        fn push_rx_bits(&mut self, value: u32, num_bits: u8) {
            for i in 0..num_bits {
                self.rx_bits.push_back((value >> i) & 1 != 0);
            }
        }

        fn push_read_response(&mut self, ack: u8, data: u32, invert_parity: bool) {
            self.push_rx_bits(ack as u32, 3);
            if ack == ACK_OK {
                self.push_rx_bits(data, 32);
                let parity = super::odd_parity(data) ^ invert_parity;
                self.rx_bits.push_back(parity);
            }
        }
    }

    impl Io for MockIo {
        fn set_clk_high(&mut self) {}

        fn set_clk_low(&mut self) {}

        fn set_data_high(&mut self) {
            self.data_out = true;
        }

        fn set_data_low(&mut self) {
            self.data_out = false;
        }

        fn is_data_high(&self) -> bool {
            false
        }

        fn set_data_output(&mut self) {
            self.output_mode = true;
        }

        fn set_data_input(&mut self) {
            self.output_mode = false;
        }

        fn clock_cycle(&mut self) {
            if self.output_mode {
                self.tx_bits.push(self.data_out);
            }
        }

        fn set_reset(&mut self, high: bool) {
            self.reset_states.push(high);
        }

        fn read_bit(&mut self) -> bool {
            self.rx_bits.pop_front().unwrap_or(false)
        }
    }

    #[test]
    fn request_byte_encoding() {
        // DPIDR read: DP(0), Read(1), A[3:2]=0b00 -> parity=1 -> 0b1010_0101 = 0xa5.
        assert_eq!(Swd::<MockIo>::make_request(false, true, DP_DPIDR), 0xa5);
        // ABORT write: DP(0), Write(0), A[3:2]=0b00 -> parity=0 -> 0b1000_0001 = 0x81.
        assert_eq!(Swd::<MockIo>::make_request(false, false, 0x00), 0x81);
        // AP read at 0x0c: AP(1), Read(1), A[3:2]=0b11 -> parity=0 -> 0b1001_1111 = 0x9f.
        assert_eq!(Swd::<MockIo>::make_request(true, true, 0x0c), 0x9f);
    }

    #[test]
    fn read_dp_success_and_parity_error() {
        let mut io = MockIo::new();
        io.push_read_response(ACK_OK, 0x2ba0_1477, false);
        io.push_read_response(ACK_OK, 0x2ba0_1477, true);

        let mut swd = Swd::new(io);
        assert_eq!(swd.read_dp(DP_DPIDR), Ok(0x2ba0_1477));
        assert_eq!(swd.read_dp(DP_DPIDR), Err(TransportError::Parity));
    }

    #[test]
    fn ack_error_variants() {
        let mut io = MockIo::new();
        io.push_rx_bits(ACK_WAIT as u32, 3);
        io.push_rx_bits(ACK_FAULT as u32, 3);
        io.push_rx_bits(0b111, 3);

        let mut swd = Swd::new(io);
        assert_eq!(swd.read_dp(DP_DPIDR), Err(TransportError::Wait));
        assert_eq!(swd.read_dp(DP_DPIDR), Err(TransportError::Fault));
        assert_eq!(swd.read_dp(DP_DPIDR), Err(TransportError::Unknown(0b111)));
        assert!(swd.driving);
    }

    #[test]
    fn write_dp_sends_request_data_parity_and_idle() {
        let mut io = MockIo::new();
        io.push_rx_bits(ACK_OK as u32, 3);

        let mut swd = Swd::new(io);
        assert_eq!(swd.write_dp(0x04, 0x5000_0000), Ok(()));
        // 8 request bits + 32 data bits + 1 parity bit + 8 idle bits = 49 bits.
        assert_eq!(swd.io.tx_bits.len(), 49);
    }

    #[test]
    fn read_ap_reads_target_then_rdbuff() {
        let mut io = MockIo::new();
        io.push_read_response(ACK_OK, 0x0000_0000, false);
        io.push_read_response(ACK_OK, 0xdead_beef, false);

        let mut swd = Swd::new(io);
        assert_eq!(swd.read_ap(0, 0x0c), Ok(0xdead_beef));
    }

    #[test]
    fn swj_sequence_handles_zero_as_256_bits() {
        let mut swd = Swd::new(MockIo::new());
        let data = [0xaa; 32];
        assert_eq!(swd.swj_sequence(0, &data), Ok(()));
        assert_eq!(swd.io.tx_bits.len(), 256);
    }

    #[test]
    fn swj_pins_controls_nreset() {
        let mut swd = Swd::new(MockIo::new());
        assert_eq!(swd.swj_pins(0x00, PIN_NRESET, 0), Ok(0x00));
        assert_eq!(swd.swj_pins(PIN_NRESET, PIN_NRESET, 0), Ok(PIN_NRESET));
        assert_eq!(swd.swj_pins(0x00, 0x01, 0), Ok(PIN_NRESET));
        assert_eq!(swd.io.reset_states, std::vec![false, true]);
    }
}
