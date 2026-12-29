#![no_std]

use dap_swd::Transport;
use dap_swd::TransportError;
use dap_swd::dp;

const ID_INFO: u8 = 0x00;
const ID_HOST_STATUS: u8 = 0x01;
const ID_CONNECT: u8 = 0x02;
const ID_DISCONNECT: u8 = 0x03;
const ID_TRANSFER_CONFIG: u8 = 0x04;
const ID_TRANSFER: u8 = 0x05;
const ID_TRANSFER_BLOCK: u8 = 0x06;
const ID_WRITE_ABORT: u8 = 0x08;
const ID_SWJ_PINS: u8 = 0x10;
const ID_SWJ_CLOCK: u8 = 0x11;
const ID_SWJ_SEQUENCE: u8 = 0x12;
const ID_SWD_CONFIGURE: u8 = 0x13;

const DAP_OK: u8 = 0x00;
const DAP_ERROR: u8 = 0xff;

const PORT_DISABLED: u8 = 0x00;
const PORT_SWD: u8 = 0x01;

const INFO_VENDOR: u8 = 0x01;
const INFO_PRODUCT: u8 = 0x02;
const INFO_CMSIS_VER: u8 = 0x04;
const INFO_CAPABILITIES: u8 = 0xf0;
const INFO_PACKET_COUNT: u8 = 0xfe;
const INFO_PACKET_SIZE: u8 = 0xff;

const CAP_SWD: u8 = 0x01;
const PACKET_COUNT: u8 = 1;
const PACKET_SIZE: u16 = 512;

const ST_OK: u8 = 0x01;
const ST_WAIT: u8 = 0x02;
const ST_FAULT: u8 = 0x04;
const ST_PROTO: u8 = 0x08;

const DEFAULT_WAIT_RETRY: u16 = 64;
const MAX_WAIT_RETRY: u16 = 128;
const CONNECT_POLL_ATTEMPTS: usize = 200;

pub struct Dap<'a, T: Transport> {
    transport: &'a mut T,
    wait_retry: u16,
}

impl<'a, T: Transport> Dap<'a, T> {
    pub fn new(transport: &'a mut T) -> Self {
        Self {
            transport,
            wait_retry: DEFAULT_WAIT_RETRY,
        }
    }

    pub fn handle(&mut self, req: &[u8], resp: &mut [u8]) -> usize {
        if resp.is_empty() {
            return 0;
        }
        if req.is_empty() {
            resp[0] = DAP_ERROR;
            return 1;
        }
        resp[0] = req[0];
        let body = &mut resp[1..];
        let written = match req[0] {
            ID_INFO => self.dap_info(req, body),
            ID_HOST_STATUS | ID_DISCONNECT | ID_SWD_CONFIGURE => Self::ack(body, DAP_OK),
            ID_CONNECT => self.dap_connect(body),
            ID_TRANSFER_CONFIG => self.dap_transfer_config(req, body),
            ID_TRANSFER => self.dap_transfer(req, body),
            ID_TRANSFER_BLOCK => self.dap_transfer_block(req, body),
            ID_WRITE_ABORT => self.dap_write_abort(req, body),
            ID_SWJ_PINS => self.dap_swj_pins(req, body),
            ID_SWJ_CLOCK => Self::ack(body, DAP_OK),
            ID_SWJ_SEQUENCE => self.dap_swj_sequence(req, body),
            _ => Self::ack(body, DAP_ERROR),
        };
        1 + written
    }

    fn ack(resp: &mut [u8], code: u8) -> usize {
        if resp.is_empty() {
            return 0;
        }
        resp[0] = code;
        1
    }

    fn dap_info(&mut self, req: &[u8], resp: &mut [u8]) -> usize {
        if resp.is_empty() {
            return 0;
        }
        let id = req.get(1).copied().unwrap_or(0);
        let text: &[u8] = match id {
            INFO_VENDOR => b"esp-daplink",
            INFO_PRODUCT => b"ESP-DAPLink CMSIS-DAP v2",
            INFO_CMSIS_VER => b"2.0.0",
            _ => b"",
        };
        if !text.is_empty() {
            if resp.len() < 1 + text.len() {
                resp[0] = 0;
                return 1;
            }
            resp[0] = text.len() as u8;
            resp[1..=text.len()].copy_from_slice(text);
            return 1 + text.len();
        }
        match id {
            INFO_CAPABILITIES if resp.len() >= 2 => {
                resp[0] = 1;
                resp[1] = CAP_SWD;
                2
            }
            INFO_PACKET_COUNT if resp.len() >= 2 => {
                resp[0] = 1;
                resp[1] = PACKET_COUNT;
                2
            }
            INFO_PACKET_SIZE if resp.len() >= 3 => {
                let bytes = PACKET_SIZE.to_le_bytes();
                resp[0] = 2;
                resp[1] = bytes[0];
                resp[2] = bytes[1];
                3
            }
            _ => {
                resp[0] = 0;
                1
            }
        }
    }

    fn dap_connect(&mut self, resp: &mut [u8]) -> usize {
        if resp.is_empty() {
            return 0;
        }
        let _ = self.transport.init();
        let _ = self.transport.read_dp(dp::DP_DPIDR);
        let req_mask = dp::CDBGPWRUPREQ | dp::CSYSPWRUPREQ;
        let ack_mask = dp::CDBGPWRUPACK | dp::CSYSPWRUPACK;
        let _ = self.transport.write_dp(dp::DP_CTRL_STAT, req_mask);

        for _ in 0..CONNECT_POLL_ATTEMPTS {
            if let Ok(stat) = self.transport.read_dp(dp::DP_CTRL_STAT)
                && stat & ack_mask == ack_mask
            {
                resp[0] = PORT_SWD;
                return 1;
            }
        }
        resp[0] = PORT_DISABLED;
        1
    }

    fn dap_transfer_config(&mut self, req: &[u8], resp: &mut [u8]) -> usize {
        if req.len() >= 6 {
            self.wait_retry = u16::from_le_bytes([req[2], req[3]]);
        }
        Self::ack(resp, DAP_OK)
    }

    fn dap_write_abort(&mut self, req: &[u8], resp: &mut [u8]) -> usize {
        if req.len() >= 6 {
            let word = u32::from_le_bytes([req[2], req[3], req[4], req[5]]);
            let _ = self.transport.write_dp(dp::DP_ABORT, word);
        }
        Self::ack(resp, DAP_OK)
    }

    fn dap_transfer(&mut self, req: &[u8], resp: &mut [u8]) -> usize {
        if resp.len() < 2 {
            return 0;
        }
        if req.len() < 3 {
            resp[0] = 0;
            resp[1] = ST_PROTO;
            return 2;
        }
        let count = req[2] as usize;
        let mut pos = 3;
        let mut rpos = 2;
        let mut done = 0u8;
        let mut status = ST_OK;

        for _ in 0..count {
            if pos >= req.len() {
                status = ST_PROTO;
                break;
            }
            let rb = req[pos];
            pos += 1;

            let apndp = rb & 0x01 != 0;
            let rnw = rb & 0x02 != 0;
            let addr = ((rb >> 2) & 0x03) << 2;
            if rb & 0xf0 != 0 {
                status = ST_PROTO;
                break;
            }

            let wdata = if !rnw {
                if pos + 4 > req.len() {
                    status = ST_PROTO;
                    break;
                }
                let v = u32::from_le_bytes(req[pos..pos + 4].try_into().unwrap());
                pos += 4;
                Some(v)
            } else {
                if rpos + 4 > resp.len() {
                    status = ST_PROTO;
                    break;
                }
                None
            };

            match self.exec_transfer(apndp, rnw, addr, wdata) {
                Ok(Some(v)) => {
                    resp[rpos..rpos + 4].copy_from_slice(&v.to_le_bytes());
                    rpos += 4;
                    done += 1;
                }
                Ok(None) => done += 1,
                Err(s) => {
                    status = s;
                    break;
                }
            }
        }

        resp[0] = done;
        resp[1] = status;
        rpos
    }

    fn exec_transfer(
        &mut self,
        apndp: bool,
        rnw: bool,
        addr: u8,
        wdata: Option<u32>,
    ) -> Result<Option<u32>, u8> {
        let mut tries = 0u16;
        let retry_limit = self.wait_retry.min(MAX_WAIT_RETRY);
        loop {
            let result = match (apndp, rnw) {
                (false, true) => self.transport.read_dp(addr).map(Some),
                (false, false) => self
                    .transport
                    .write_dp(addr, wdata.unwrap_or(0))
                    .map(|_| None),
                (true, true) => self.transport.read_ap(0, addr).map(Some),
                (true, false) => self
                    .transport
                    .write_ap(0, addr, wdata.unwrap_or(0))
                    .map(|_| None),
            };
            match result {
                Ok(v) => return Ok(v),
                Err(TransportError::Wait) if tries < retry_limit => tries += 1,
                Err(TransportError::Wait) => return Err(ST_WAIT),
                Err(TransportError::Fault) => return Err(ST_FAULT),
                Err(TransportError::Parity) | Err(TransportError::Unknown(_)) => {
                    return Err(ST_PROTO);
                }
            }
        }
    }

    fn dap_transfer_block(&mut self, req: &[u8], resp: &mut [u8]) -> usize {
        if resp.len() < 3 {
            return 0;
        }
        if req.len() < 5 {
            resp[..3].copy_from_slice(&[0, 0, ST_PROTO]);
            return 3;
        }
        let max_reads = resp.len().saturating_sub(3) / 4;
        let req_count = u16::from_le_bytes([req[2], req[3]]) as usize;
        let rb = req[4];
        let apndp = rb & 0x01 != 0;
        let rnw = rb & 0x02 != 0;
        let addr = ((rb >> 2) & 0x03) << 2;
        if rb & 0xf0 != 0 {
            resp[..3].copy_from_slice(&[0, 0, ST_PROTO]);
            return 3;
        }

        let count = if rnw {
            req_count.min(max_reads)
        } else {
            req_count
        };
        let mut pos = 5;
        let mut rpos = 3;
        let mut done = 0u16;
        let mut status = ST_OK;

        for _ in 0..count {
            let wdata = if !rnw {
                if pos + 4 > req.len() {
                    status = ST_PROTO;
                    break;
                }
                let v = u32::from_le_bytes(req[pos..pos + 4].try_into().unwrap());
                pos += 4;
                Some(v)
            } else {
                None
            };

            match self.exec_transfer(apndp, rnw, addr, wdata) {
                Ok(Some(v)) => {
                    resp[rpos..rpos + 4].copy_from_slice(&v.to_le_bytes());
                    rpos += 4;
                    done += 1;
                }
                Ok(None) => done += 1,
                Err(s) => {
                    status = s;
                    break;
                }
            }
        }

        resp[0..2].copy_from_slice(&done.to_le_bytes());
        resp[2] = status;
        rpos
    }

    fn dap_swj_sequence(&mut self, req: &[u8], resp: &mut [u8]) -> usize {
        if req.len() < 2 {
            return Self::ack(resp, DAP_ERROR);
        }
        let bits = if req[1] == 0 { 256 } else { req[1] as usize };
        let nbytes = bits.div_ceil(8);
        if req.len() < 2 + nbytes {
            return Self::ack(resp, DAP_ERROR);
        }
        let _ = self.transport.swj_sequence(req[1], &req[2..2 + nbytes]);
        Self::ack(resp, DAP_OK)
    }

    fn dap_swj_pins(&mut self, req: &[u8], resp: &mut [u8]) -> usize {
        if req.len() < 10 {
            return Self::ack(resp, DAP_ERROR);
        }
        let wait = u32::from_le_bytes([req[6], req[7], req[8], req[9]]);
        let pins = self
            .transport
            .swj_pins(req[1], req[2], wait)
            .unwrap_or(0x00);
        Self::ack(resp, pins)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::collections::VecDeque;
    use std::vec::Vec;

    use dap_swd::Transport;
    use dap_swd::TransportError;
    use dap_swd::dp;

    use super::CAP_SWD;
    use super::DAP_ERROR;
    use super::DAP_OK;
    use super::Dap;
    use super::ID_CONNECT;
    use super::ID_INFO;
    use super::ID_SWJ_PINS;
    use super::ID_SWJ_SEQUENCE;
    use super::ID_TRANSFER;
    use super::ID_TRANSFER_BLOCK;
    use super::ID_TRANSFER_CONFIG;
    use super::ID_WRITE_ABORT;
    use super::INFO_CAPABILITIES;
    use super::INFO_PACKET_COUNT;
    use super::INFO_PACKET_SIZE;
    use super::INFO_VENDOR;
    use super::PORT_DISABLED;
    use super::PORT_SWD;
    use super::ST_FAULT;
    use super::ST_OK;
    use super::ST_PROTO;
    use super::ST_WAIT;

    #[derive(Default)]
    struct MockTransport {
        inited: bool,
        dp_reads: VecDeque<Result<u32, TransportError>>,
        dp_writes: Vec<(u8, u32)>,
        ap_reads: VecDeque<Result<u32, TransportError>>,
        ap_writes: Vec<(u8, u32)>,
        swj_seq_calls: Vec<(u8, Vec<u8>)>,
        swj_pins_result: u8,
    }

    impl Transport for MockTransport {
        fn init(&mut self) -> Result<(), TransportError> {
            self.inited = true;
            Ok(())
        }

        fn swj_sequence(&mut self, count: u8, data: &[u8]) -> Result<(), TransportError> {
            self.swj_seq_calls.push((count, data.to_vec()));
            Ok(())
        }

        fn swj_pins(
            &mut self,
            _pin_out: u8,
            _pin_sel: u8,
            _wait_ms: u32,
        ) -> Result<u8, TransportError> {
            Ok(self.swj_pins_result)
        }

        fn read_dp(&mut self, _addr: u8) -> Result<u32, TransportError> {
            self.dp_reads.pop_front().unwrap_or(Ok(0))
        }

        fn write_dp(&mut self, addr: u8, val: u32) -> Result<(), TransportError> {
            self.dp_writes.push((addr, val));
            Ok(())
        }

        fn read_ap(&mut self, _select: u8, _addr: u8) -> Result<u32, TransportError> {
            self.ap_reads.pop_front().unwrap_or(Ok(0))
        }

        fn write_ap(&mut self, _select: u8, addr: u8, data: u32) -> Result<(), TransportError> {
            self.ap_writes.push((addr, data));
            Ok(())
        }
    }

    #[test]
    fn dap_info_responses() {
        let mut transport = MockTransport::default();
        let mut dap = Dap::new(&mut transport);
        let mut resp = [0u8; 64];

        let n = dap.handle(&[ID_INFO, INFO_VENDOR], &mut resp);
        assert_eq!(resp[0], ID_INFO);
        assert_eq!(&resp[2..n], b"esp-daplink");

        let n = dap.handle(&[ID_INFO, INFO_CAPABILITIES], &mut resp);
        assert_eq!(&resp[..n], &[ID_INFO, 1, CAP_SWD]);

        let n = dap.handle(&[ID_INFO, INFO_PACKET_COUNT], &mut resp);
        assert_eq!(&resp[..n], &[ID_INFO, 1, 1]);

        let n = dap.handle(&[ID_INFO, INFO_PACKET_SIZE], &mut resp);
        assert_eq!(&resp[..n], &[ID_INFO, 2, 0x00, 0x02]);
    }

    #[test]
    fn dap_connect_power_up_and_timeout() {
        let mut transport = MockTransport::default();
        transport.dp_reads.push_back(Ok(0x2ba0_1477));
        transport
            .dp_reads
            .push_back(Ok(dp::CDBGPWRUPACK | dp::CSYSPWRUPACK));
        let mut dap = Dap::new(&mut transport);
        let mut resp = [0u8; 16];

        let n = dap.handle(&[ID_CONNECT, PORT_SWD], &mut resp);
        assert_eq!(&resp[..n], &[ID_CONNECT, PORT_SWD]);

        let mut fail_transport = MockTransport::default();
        let mut fail_dap = Dap::new(&mut fail_transport);
        let n = fail_dap.handle(&[ID_CONNECT, PORT_SWD], &mut resp);
        assert_eq!(&resp[..n], &[ID_CONNECT, PORT_DISABLED]);
    }

    #[test]
    fn dap_transfer_reads_writes_and_retries_wait() {
        let mut transport = MockTransport::default();
        transport.dp_reads.push_back(Err(TransportError::Wait));
        transport.dp_reads.push_back(Ok(0x1234_5678));
        let mut dap = Dap::new(&mut transport);
        let mut resp = [0u8; 64];

        // Configure wait retry = 2.
        let n = dap.handle(&[ID_TRANSFER_CONFIG, 0, 2, 0, 0, 0], &mut resp);
        assert_eq!(&resp[..n], &[ID_TRANSFER_CONFIG, DAP_OK]);

        // 2 transfers: DP read @0x00, then AP write @0x04 with 0xdead_beef.
        let mut req = Vec::from([ID_TRANSFER, 0, 2, 0x02, 0x05]);
        req.extend_from_slice(&0xdead_beefu32.to_le_bytes());

        let n = dap.handle(&req, &mut resp);
        assert_eq!(n, 7);
        assert_eq!(resp[0], ID_TRANSFER);
        assert_eq!(resp[1], 2);
        assert_eq!(resp[2], ST_OK);
        assert_eq!(
            u32::from_le_bytes(resp[3..7].try_into().unwrap()),
            0x1234_5678
        );
        assert_eq!(transport.ap_writes, std::vec![(0x04, 0xdead_beef)]);
    }

    #[test]
    fn dap_transfer_reports_fault_wait_and_short_buffer() {
        let mut transport = MockTransport::default();
        transport.dp_reads.push_back(Err(TransportError::Fault));
        transport.dp_reads.push_back(Err(TransportError::Wait));
        let mut dap = Dap::new(&mut transport);
        let mut resp = [0u8; 16];

        dap.handle(&[ID_TRANSFER_CONFIG, 0, 0, 0, 0, 0], &mut resp);

        let n = dap.handle(&[ID_TRANSFER, 0, 1, 0x02], &mut resp);
        assert_eq!(&resp[..n], &[ID_TRANSFER, 0, ST_FAULT]);

        let n = dap.handle(&[ID_TRANSFER, 0, 1, 0x02], &mut resp);
        assert_eq!(&resp[..n], &[ID_TRANSFER, 0, ST_WAIT]);

        // Too-small response buffer for a 4-byte read does not panic.
        let mut tiny = [0u8; 5];
        let n = dap.handle(&[ID_TRANSFER, 0, 1, 0x02], &mut tiny);
        assert_eq!(&tiny[..n], &[ID_TRANSFER, 0, ST_PROTO]);
    }

    #[test]
    fn dap_transfer_block_reads_and_writes() {
        let mut transport = MockTransport::default();
        transport.ap_reads.push_back(Ok(0x1111_2222));
        transport.ap_reads.push_back(Ok(0x3333_4444));
        let mut dap = Dap::new(&mut transport);
        let mut resp = [0u8; 32];

        // AP read block of 2 words at addr 0x0c (rb = 0x0f).
        let n = dap.handle(&[ID_TRANSFER_BLOCK, 0, 2, 0, 0x0f], &mut resp);
        assert_eq!(n, 12);
        assert_eq!(&resp[..4], &[ID_TRANSFER_BLOCK, 2, 0, ST_OK]);
        assert_eq!(
            u32::from_le_bytes(resp[4..8].try_into().unwrap()),
            0x1111_2222
        );
        assert_eq!(
            u32::from_le_bytes(resp[8..12].try_into().unwrap()),
            0x3333_4444
        );
    }

    #[test]
    fn dap_misc_commands() {
        let mut transport = MockTransport {
            swj_pins_result: 0x80,
            ..MockTransport::default()
        };
        let mut dap = Dap::new(&mut transport);
        let mut resp = [0u8; 16];

        let n = dap.handle(&[ID_WRITE_ABORT, 0, 0x1e, 0, 0, 0], &mut resp);
        assert_eq!(&resp[..n], &[ID_WRITE_ABORT, DAP_OK]);

        let n = dap.handle(&[ID_SWJ_PINS, 0x80, 0x80, 0, 0, 0, 0, 0, 0, 0], &mut resp);
        assert_eq!(&resp[..n], &[ID_SWJ_PINS, 0x80]);

        // 0 bits in SWJ_Sequence means 256 bits (32 bytes).
        let mut seq_req = Vec::with_capacity(34);
        seq_req.push(ID_SWJ_SEQUENCE);
        seq_req.push(0);
        seq_req.extend_from_slice(&[0xff; 32]);
        let n = dap.handle(&seq_req, &mut resp);
        assert_eq!(&resp[..n], &[ID_SWJ_SEQUENCE, DAP_OK]);

        let n = dap.handle(&[0x7f], &mut resp);
        assert_eq!(&resp[..n], &[0x7f, DAP_ERROR]);

        assert_eq!(transport.dp_writes, std::vec![(dp::DP_ABORT, 0x1e)]);
        assert_eq!(transport.swj_seq_calls.len(), 1);
        assert_eq!(transport.swj_seq_calls[0].0, 0);
        assert_eq!(transport.swj_seq_calls[0].1.len(), 32);
    }
}
