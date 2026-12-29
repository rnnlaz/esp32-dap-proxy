use dap_frame::Deframer;
use dap_frame::FrameError;
use embassy_net::IpListenEndpoint;
use embassy_net::Stack;
use embassy_net::tcp::TcpSocket;
use embedded_io_async::Write;

use crate::channel::Channel;
use crate::channel::ChannelError;

const MAX_PAYLOAD_LEN: usize = 1024;
const READ_CHUNK_LEN: usize = 128;

pub struct TcpChannel<'a> {
    socket: TcpSocket<'a>,
    port: u16,
    deframer: Deframer<MAX_PAYLOAD_LEN>,
    rx_chunk: [u8; READ_CHUNK_LEN],
    rx_pos: usize,
    rx_len: usize,
}

impl<'a> TcpChannel<'a> {
    pub fn new(
        stack: Stack<'a>,
        port: u16,
        rx_buffer: &'a mut [u8],
        tx_buffer: &'a mut [u8],
    ) -> Self {
        let mut socket = TcpSocket::new(stack, rx_buffer, tx_buffer);
        socket.set_timeout(None);
        Self {
            socket,
            port,
            deframer: Deframer::new(),
            rx_chunk: [0u8; READ_CHUNK_LEN],
            rx_pos: 0,
            rx_len: 0,
        }
    }
}

impl Channel for TcpChannel<'_> {
    async fn accept(&mut self) -> Result<(), ChannelError> {
        self.socket
            .accept(IpListenEndpoint {
                addr: None,
                port: self.port,
            })
            .await
            .map_err(|_| ChannelError::Accept)
    }

    async fn recv_frame(&mut self, buf: &mut [u8]) -> Result<usize, ChannelError> {
        loop {
            while self.rx_pos < self.rx_len {
                let byte = self.rx_chunk[self.rx_pos];
                self.rx_pos += 1;
                match self.deframer.feed(byte) {
                    Ok(Some(frame)) => {
                        if frame.len() > buf.len() {
                            return Err(ChannelError::FrameTooLarge);
                        }
                        buf[..frame.len()].copy_from_slice(frame);
                        return Ok(frame.len());
                    }
                    Ok(None) => {}
                    Err(FrameError::FrameTooLarge(_)) => return Err(ChannelError::FrameTooLarge),
                    Err(FrameError::Garbage) => return Err(ChannelError::Garbage),
                }
            }

            let n = self
                .socket
                .read(&mut self.rx_chunk)
                .await
                .map_err(|_| ChannelError::Disconnected)?;
            if n == 0 {
                return Err(ChannelError::Disconnected);
            }
            self.rx_pos = 0;
            self.rx_len = n;
        }
    }

    async fn send_frame(&mut self, buf: &[u8]) -> Result<(), ChannelError> {
        let header =
            dap_frame::encode_header(buf.len()).map_err(|_| ChannelError::FrameTooLarge)?;
        self.socket
            .write_all(&header)
            .await
            .map_err(|_| ChannelError::Disconnected)?;
        self.socket
            .write_all(buf)
            .await
            .map_err(|_| ChannelError::Disconnected)?;
        self.socket
            .flush()
            .await
            .map_err(|_| ChannelError::Disconnected)
    }

    fn finish(&mut self) {
        self.socket.abort();
        self.deframer.reset();
        self.rx_pos = 0;
        self.rx_len = 0;
    }
}
