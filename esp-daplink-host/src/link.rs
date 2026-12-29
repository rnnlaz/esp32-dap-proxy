use std::error::Error;
use std::fmt;
use std::io;
use std::io::ErrorKind;
use std::time::Duration;
use std::time::Instant;

use dap_frame::FRAME_MAGIC;
use dap_frame::FrameError;
use dap_frame::HEADER_LEN;
use dap_frame::MAX_FRAME_LEN;
use socket2::Socket;
use socket2::TcpKeepalive;
use tokio::io::AsyncReadExt;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio::time;

use crate::metrics;

#[derive(Debug)]
pub enum LinkError {
    Io(io::Error),
    Disconnected,
    Timeout,
    Frame(FrameError),
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LinkError::Io(e) => write!(f, "链路 IO 错误: {e}"),
            LinkError::Disconnected => write!(f, "链路已断开"),
            LinkError::Timeout => write!(f, "链路超时"),
            LinkError::Frame(e) => write!(f, "帧协议错误: {e}"),
        }
    }
}

impl Error for LinkError {}

impl From<FrameError> for LinkError {
    fn from(err: FrameError) -> Self {
        LinkError::Frame(err)
    }
}

pub struct DapLink {
    addr: String,
    stream: Option<TcpStream>,
    read_timeout: Duration,
    write_timeout: Duration,
}

impl DapLink {
    pub fn new(addr: impl Into<String>) -> Self {
        Self {
            addr: addr.into(),
            stream: None,
            // Keep timeouts below the host USB URB timeout.
            read_timeout: Duration::from_secs(2),
            write_timeout: Duration::from_secs(1),
        }
    }

    fn disconnect(&mut self) {
        if self.stream.take().is_some() {
            tracing::debug!("[link:{}] 连接已断开，等待按需重连", self.addr);
        }
    }

    async fn connect(&mut self) -> Result<(), LinkError> {
        let fut = TcpStream::connect(&self.addr);
        let stream = time::timeout(self.write_timeout, fut)
            .await
            .map_err(|_| LinkError::Timeout)?
            .map_err(LinkError::Io)?;
        let _ = stream.set_nodelay(true);

        let std_stream = stream.into_std().map_err(LinkError::Io)?;
        let socket = Socket::from(std_stream);
        let keepalive = TcpKeepalive::new()
            .with_time(Duration::from_secs(10))
            .with_interval(Duration::from_secs(5));
        let _ = socket.set_tcp_keepalive(&keepalive);

        let stream = TcpStream::from_std(socket.into()).map_err(LinkError::Io)?;

        tracing::info!("[link:{}] 已连接 ESP32 DAP 通道", self.addr);
        self.stream = Some(stream);
        Ok(())
    }

    async fn ensure(&mut self) -> Result<(), LinkError> {
        if self.stream.is_none() {
            self.connect().await?;
        }
        Ok(())
    }

    async fn read_exact(&mut self, buf: &mut [u8]) -> Result<(), LinkError> {
        let stream = self.stream.as_mut().ok_or(LinkError::Disconnected)?;
        match time::timeout(self.read_timeout, stream.read_exact(buf)).await {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(e)) if e.kind() == ErrorKind::UnexpectedEof => Err(LinkError::Disconnected),
            Ok(Err(e)) => Err(LinkError::Io(e)),
            Err(_) => Err(LinkError::Timeout),
        }
    }

    async fn write_all(&mut self, data: &[u8]) -> Result<(), LinkError> {
        let stream = self.stream.as_mut().ok_or(LinkError::Disconnected)?;
        match time::timeout(self.write_timeout, stream.write_all(data)).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => Err(LinkError::Io(e)),
            Err(_) => Err(LinkError::Timeout),
        }
    }

    pub async fn request(&mut self, payload: &[u8]) -> Result<Vec<u8>, LinkError> {
        if payload.len() > MAX_FRAME_LEN {
            return Err(FrameError::FrameTooLarge(payload.len()).into());
        }
        metrics::bump(&metrics::LINK_REQUESTS);
        let started = Instant::now();
        let err = match self.try_request(payload).await {
            Ok(resp) => {
                metrics::note_rtt(started.elapsed().as_micros() as u64);
                return Ok(resp);
            }
            Err(e) => e,
        };
        tracing::warn!("[link:{}] 请求失败（{err}），重连后重试一次", self.addr);
        metrics::bump(&metrics::LINK_RETRIES);
        self.disconnect();
        if let Err(e) = self.connect().await {
            metrics::note_link_error(e.to_string());
            return Err(e);
        }
        match self.try_request(payload).await {
            Ok(resp) => {
                metrics::note_rtt(started.elapsed().as_micros() as u64);
                Ok(resp)
            }
            Err(e) => {
                metrics::note_link_error(e.to_string());
                Err(e)
            }
        }
    }

    async fn try_request(&mut self, payload: &[u8]) -> Result<Vec<u8>, LinkError> {
        self.ensure().await?;

        let header = dap_frame::encode_header(payload.len())?;
        let mut wire = Vec::with_capacity(HEADER_LEN + payload.len());
        wire.extend_from_slice(&header);
        wire.extend_from_slice(payload);

        if let Err(e) = self.write_all(&wire).await {
            self.disconnect();
            return Err(e);
        }

        match self.read_frame().await {
            Ok(resp) => Ok(resp),
            Err(e) => {
                self.disconnect();
                Err(e)
            }
        }
    }

    async fn read_frame(&mut self) -> Result<Vec<u8>, LinkError> {
        let mut skipped = 0usize;
        loop {
            let mut byte = [0u8; 1];
            self.read_exact(&mut byte).await?;
            if byte[0] == FRAME_MAGIC {
                break;
            }
            skipped += 1;
            if skipped > MAX_FRAME_LEN {
                return Err(FrameError::Garbage.into());
            }
        }
        let mut len_bytes = [0u8; 2];
        self.read_exact(&mut len_bytes).await?;
        let len = dap_frame::decode_len(len_bytes);
        if len > MAX_FRAME_LEN {
            return Err(FrameError::FrameTooLarge(len).into());
        }
        let mut payload = vec![0u8; len];
        self.read_exact(&mut payload).await?;
        Ok(payload)
    }
}

#[cfg(test)]
mod tests {
    use dap_frame::FRAME_MAGIC;
    use dap_frame::FrameError;
    use dap_frame::MAX_FRAME_LEN;
    use tokio::io::AsyncReadExt;
    use tokio::io::AsyncWriteExt;
    use tokio::net::TcpListener;

    use super::DapLink;
    use super::LinkError;

    #[tokio::test]
    async fn request_roundtrip_and_leading_noise() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut hdr = [0u8; 3];
            socket.read_exact(&mut hdr).await.unwrap();
            assert_eq!(hdr[0], FRAME_MAGIC);
            let len = dap_frame::decode_len([hdr[1], hdr[2]]);
            let mut req = vec![0u8; len];
            socket.read_exact(&mut req).await.unwrap();
            assert_eq!(req, [0x00, 0x01]);

            let resp = [0x00, 0x02, b'o', b'k'];
            let resp_hdr = dap_frame::encode_header(resp.len()).unwrap();
            socket.write_all(&[0x00, 0xff]).await.unwrap();
            socket.write_all(&resp_hdr).await.unwrap();
            socket.write_all(&resp).await.unwrap();
        });

        let mut link = DapLink::new(addr.to_string());
        let resp = link.request(&[0x00, 0x01]).await.unwrap();
        assert_eq!(resp, [0x00, 0x02, b'o', b'k']);
        server.await.unwrap();
    }

    #[tokio::test]
    async fn request_rejects_oversized_payload() {
        let mut link = DapLink::new("127.0.0.1:1");
        let big = vec![0u8; MAX_FRAME_LEN + 1];
        let err = link.request(&big).await.unwrap_err();
        assert!(matches!(
            err,
            LinkError::Frame(FrameError::FrameTooLarge(n)) if n == MAX_FRAME_LEN + 1
        ));
    }
}
