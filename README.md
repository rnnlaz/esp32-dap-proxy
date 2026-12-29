# esp32-dap-proxy

将 ESP32-C3 作为无线 CMSIS-DAP v2 调试探头使用：固件通过 Wi-Fi TCP 与 PC 通信，PC 端通过 USB/IP 协议模拟为 USB 探头，供 `probe-rs` 对 Cortex-M 目标芯片进行烧录与调试。

```text
probe-rs
  │  USB/IP（WSL: vhci-hcd）
  ▼
esp-daplink-host（PC 端）
  │  Wi-Fi TCP（dap-frame）
  ▼
esp-daplink-target（ESP32-C3 固件）
  │  GPIO 位带 SWD
  ▼
Cortex-M 目标芯片
```

## 目录结构

```text
crates/
├── dap-frame          # no_std 帧协议编解码（Host 与 Target 共用）
├── dap-swd            # no_std SWD 传输层、DP 寄存器定义与 IO trait
└── cmsis-dap          # no_std CMSIS-DAP 命令处理器
esp-daplink-host/      # PC 端 USB/IP 服务与 Web 控制台
esp-daplink-target/    # ESP32-C3 固件（独立构建，使用 riscv32imc 目标）
```

## 环境

- 硬件：ESP32-C3、Cortex-M 目标板；接线 `GPIO0 -> SWCLK`、`GPIO1 -> SWDIO`、共地
- WSL：`usbip` 客户端、`probe-rs`
- 固件：esp-rs 工具链（`rustup target add riscv32imc-unknown-none-elf`）、`cargo install espflash`

## 使用

### 1. 固件

在 `esp-daplink-target/` 下复制 `.env.example` 为 `.env`，填入 Wi-Fi 凭据：

```env
SSID=Your_WiFi_Name
PASSWORD=Your_WiFi_Password
```

烧录并启动串口监视：

```bash
cd esp-daplink-target
cargo run --release
```

串口输出 `Got IP: x.x.x.x` 后记录该地址。

### 2. Host

在仓库根目录运行：

```bash
cargo run --release -p esp-daplink-host -- --target x.x.x.x:8080
```

可用 `--listen` 和 `--web` 调整 USB/IP 与 Web 控制台监听地址，设置 `RUST_LOG=debug` 开启调试日志。

![success_connect](docs/images/success.png)

### 3. WSL 挂载虚拟 USB 设备

在 WSL 终端执行以下命令（`<HOST_IP>` 为 Windows 主机 IP，需在防火墙放行 TCP `3240` 入站）：

```bash
modprobe vhci-hcd
usbip list -r <HOST_IP>
usbip attach -r <HOST_IP> -b 1-1
usbip port
```

示例输出：

```text
Imported USB devices
====================
Port 00: <Port in Use> at High Speed(480Mbps)
       Generic : pid.codes Test PID (1209:0001)
       1-1 -> usbip://172.31.144.1:3240/1-1
           -> remote bus/dev 001/001
```

![usbip_attach](docs/images/attach.png)

### 4. 调试

```bash
probe-rs list
probe-rs info --protocol swd --verbose
```

安装 VS Code `probe-rs-debugger` 扩展后可直接断点调试（启动调试后需手动 Reset 目标芯片）。若通信不稳定，可调整 [bitbang.rs](esp-daplink-target/src/bitbang.rs) 中的 `DEFAULT_DELAY`，或将 `SWDIO` 改为 `OpenDrain` 并外接上拉电阻。

![debug](docs/images/debug.png)

![breakpoint](docs/images/breakpoint.png)

Web 控制台默认地址：http://127.0.0.1:3241

## 开发与测试

在仓库根目录运行共享库与 Host 端的格式检查、静态检查和单元测试：

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## 未实现

- ESP32 在线扫描与模式配置
- JTAG 协议
- 部分 SWD / DAP 扩展命令
- UART / BLE 桥接
