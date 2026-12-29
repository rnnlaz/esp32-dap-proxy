mod bridge;
mod descriptors;
mod link;
mod logs;
mod metrics;
mod usbip;
mod web;

use std::env;
use std::process::ExitCode;

use tracing_subscriber::EnvFilter;

const DEFAULT_LISTEN: &str = "0.0.0.0:3240";
const DEFAULT_TARGET: &str = "192.168.137.151:8080";
const DEFAULT_WEB: &str = "127.0.0.1:3241";

#[derive(Debug, Clone, PartialEq, Eq)]
struct Args {
    listen: String,
    target: String,
    web: String,
}

#[derive(Debug, PartialEq, Eq)]
enum ParseError {
    Help,
    Invalid(String),
}

fn usage() -> String {
    format!(
        "\
esp-daplink-host - 虚拟 USB CMSIS-DAP v2 探头（USB/IP 服务器）

用法:
  esp-daplink-host [--listen <addr>] [--target <host:port>] [--web <addr>]

选项:
  --listen <addr>       USB/IP 监听地址（默认 {DEFAULT_LISTEN}）
  --target <host:port>  ESP32 DAP TCP 地址（默认 {DEFAULT_TARGET}）
  --web <addr>          Web 控制台监听地址（默认 {DEFAULT_WEB}）
  -h, --help            显示本帮助

环境变量:
  RUST_LOG              日志级别，例如 RUST_LOG=debug（默认 info）"
    )
}

impl Args {
    fn parse<I: Iterator<Item = String>>(mut it: I) -> Result<Self, ParseError> {
        let mut listen = DEFAULT_LISTEN.to_string();
        let mut target = DEFAULT_TARGET.to_string();
        let mut web = DEFAULT_WEB.to_string();

        while let Some(arg) = it.next() {
            match arg.as_str() {
                "--listen" => {
                    listen = it
                        .next()
                        .ok_or_else(|| ParseError::Invalid("--listen 缺少参数值".to_string()))?;
                }
                "--target" => {
                    target = it
                        .next()
                        .ok_or_else(|| ParseError::Invalid("--target 缺少参数值".to_string()))?;
                }
                "--web" => {
                    web = it
                        .next()
                        .ok_or_else(|| ParseError::Invalid("--web 缺少参数值".to_string()))?;
                }
                "-h" | "--help" => return Err(ParseError::Help),
                other => return Err(ParseError::Invalid(format!("未知参数: {other}"))),
            }
        }

        Ok(Self {
            listen,
            target,
            web,
        })
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;

    let args = match Args::parse(env::args().skip(1)) {
        Ok(a) => a,
        Err(ParseError::Help) => {
            println!("{}", usage());
            return ExitCode::SUCCESS;
        }
        Err(ParseError::Invalid(msg)) => {
            eprintln!("{msg}\n\n{}", usage());
            return ExitCode::FAILURE;
        }
    };

    logs::init();
    metrics::mark_start();

    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer())
        .with(logs::HubLayer)
        .init();

    tracing::info!(
        "USB/IP Server 启动: 监听 {} -> 目标 DAP {}",
        args.listen,
        args.target
    );

    let web_addr = args.web.clone();
    let target = args.target.clone();
    let listen = args.listen.clone();
    tokio::spawn(async move {
        if let Err(e) = web::serve(&web_addr, target, listen).await {
            tracing::error!("Web 控制台异常退出: {e}");
        }
    });

    if let Err(e) = usbip::serve(&args.listen, &args.target).await {
        tracing::error!("服务器异常退出: {e}");
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::Args;
    use super::DEFAULT_LISTEN;
    use super::DEFAULT_TARGET;
    use super::DEFAULT_WEB;
    use super::ParseError;

    fn parse(args: &[&str]) -> Result<Args, ParseError> {
        Args::parse(args.iter().map(|s| (*s).to_string()))
    }

    #[test]
    fn parse_defaults_and_overrides() {
        assert_eq!(
            parse(&[]),
            Ok(Args {
                listen: DEFAULT_LISTEN.to_string(),
                target: DEFAULT_TARGET.to_string(),
                web: DEFAULT_WEB.to_string(),
            })
        );

        assert_eq!(
            parse(&[
                "--listen",
                "127.0.0.1:4000",
                "--target",
                "10.0.0.2:8080",
                "--web",
                "127.0.0.1:4001",
            ]),
            Ok(Args {
                listen: "127.0.0.1:4000".to_string(),
                target: "10.0.0.2:8080".to_string(),
                web: "127.0.0.1:4001".to_string(),
            })
        );
    }

    #[test]
    fn parse_help_and_errors() {
        assert_eq!(parse(&["--help"]), Err(ParseError::Help));
        assert!(matches!(parse(&["--target"]), Err(ParseError::Invalid(_))));
        assert!(matches!(parse(&["--nope"]), Err(ParseError::Invalid(_))));
    }
}
