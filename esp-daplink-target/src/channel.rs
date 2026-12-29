use cmsis_dap::Dap;
use dap_swd::Transport;
use esp_println::println;

const FRAME_BUF_LEN: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelError {
    Accept,
    Disconnected,
    Garbage,
    FrameTooLarge,
}

pub trait Channel {
    async fn accept(&mut self) -> Result<(), ChannelError>;

    async fn recv_frame(&mut self, buf: &mut [u8]) -> Result<usize, ChannelError>;

    async fn send_frame(&mut self, buf: &[u8]) -> Result<(), ChannelError>;

    fn finish(&mut self);
}

pub async fn run<C: Channel, T: Transport>(ch: &mut C, transport: &mut T) {
    loop {
        match ch.accept().await {
            Ok(()) => {
                println!("[host] client connected");
                serve_session(ch, transport).await;
                println!("[host] client disconnected");
            }
            Err(e) => {
                println!("[host] accept failed: {:?}", e);
            }
        }
        ch.finish();
    }
}

async fn serve_session<C: Channel, T: Transport>(ch: &mut C, transport: &mut T) {
    let mut dap = Dap::new(transport);
    let mut frame = [0u8; FRAME_BUF_LEN];
    let mut resp = [0u8; FRAME_BUF_LEN];

    loop {
        let n = match ch.recv_frame(&mut frame).await {
            Ok(n) => n,
            Err(e) => {
                println!("[dap] session end: {:?}", e);
                return;
            }
        };
        let rn = dap.handle(&frame[..n], &mut resp);
        if ch.send_frame(&resp[..rn]).await.is_err() {
            return;
        }
    }
}
