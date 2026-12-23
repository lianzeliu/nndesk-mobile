<!-- @author kongweiguang -->

<div align="center">
  <img src="ios/Resources/AppIcon.png" width="76" height="76" alt="nnDesk Mobile 图标" />
  <h1>nnDesk Mobile</h1>
  <p><strong><a href="https://github.com/kongweiguang/nndesk">nnDesk</a> 官方原生移动端远程桌面客户端（Android / iOS）</strong></p>
  <p>共享 Rust + Iroh 1.5 P2P 内核 · 原生硬件解码 · 沉浸式触控远控与内置工具箱</p>
  <p><a href="README.md">English</a> · <strong>简体中文</strong></p>
  <p>
    <a href="#界面一览">界面一览</a> ·
    <a href="#核心能力">核心能力</a> ·
    <a href="#项目结构">项目结构</a> ·
    <a href="#平台支持">平台支持</a> ·
    <a href="#快速开始">快速开始</a> ·
    <a href="#nndesk-产品生态">产品生态</a> ·
    <a href="docs/design-mobile.md">设计规范</a>
  </p>
</div>

![nnDesk Mobile 横屏沉浸远控实机截图：局域网 P2P 59fps 实时 1080p HEVC 硬解画面与控制中心抽屉](docs/assets/readme/session-control-center.png)

**nnDesk Mobile** 是开源远程桌面软件 [**nnDesk**](https://github.com/kongweiguang/nndesk) 的官方移动端客户端，面向 Android（Jetpack Compose）与 iOS / iPadOS（Swift 6 + SwiftUI）构建，底层共享同一套 Rust 内核（`nndesk-mobile-core`）。

客户端定位于**纯主控端**，专注用手机和平板远程操控电脑、传输文件。无需注册账号即可通过局域网 mDNS 或协助口令直连桌面端，也可以接入自建服务端 [**nnDesk Server**](https://github.com/kongweiguang/nndesk-server)，同步同账号电脑列表并发起免密信任连接。

<sub>Android（Pixel 8 / API 35）实机界面实拍，通过 Iroh 1.5 P2P 直连 nnDesk 桌面端。</sub>

## 界面一览

<table>
  <tr>
    <td align="center" width="33%">
      <img src="docs/assets/readme/device-detail.png" alt="设备详情页：Apple HIG 设备指挥卡、2×2 快捷工具与常用应用" /><br />
      <sub><b>设备详情</b></sub>
    </td>
    <td align="center" width="33%">
      <img src="docs/assets/readme/quick-assist.png" alt="远程协助页：口令自动拆填、最近连接与局域网 mDNS 自动发现" /><br />
      <sub><b>远程协助与局域网发现</b></sub>
    </td>
    <td align="center" width="33%">
      <img src="docs/assets/readme/devices.png" alt="设备主控台列表" /><br />
      <sub><b>设备主控台</b></sub>
    </td>
  </tr>
</table>

<details>
<summary>查看更多实机截图（内置紧凑 PC 虚拟全键盘 / 远程终端与 6×10 极客键盘 / 本机网络与链路诊断）</summary>

<br />

![nnDesk Mobile 内置紧凑 PC 虚拟全键盘、视口推屏避让与 3ms LAN P2P 实时画面](docs/assets/readme/session-keyboard.png)

![nnDesk Mobile 原生多标签远程终端、快捷指令条与内置 6×10 极客全键盘](docs/assets/readme/remote-terminal.png)

<p align="center">
  <img src="docs/assets/readme/link-diagnosis.png" width="320" alt="nnDesk Mobile 本机网络环境体检与白话链路诊断：自动识别 NAT 类型并一键生成 Clash/Surge/Sing-box 规则" />
</p>

</details>

## 核心能力

- **共享 Rust + Iroh 1.5 内核**：直接复用 `nnDesk` 的线缆协议（v3）、四平面 QUIC 复用与 TLS 1.3 端到端加密通道，通过 UniFFI 控制面与零拷贝 C / JNI 媒体桥接入 Android 和 iOS。
- **原生硬件解码与低延迟音频**：Android 端使用 NDK `AMediaCodec` 直绘 `SurfaceView`，iOS 端使用 `AVSampleBufferDisplayLayer.sampleBufferRenderer` 零拷贝渲染；双端内置纯 Rust Opus 无锁音频拉取与麦克风语音对讲，切网时自动单飞重连，退后台后停止请求无效关键帧并在返回前台时秒速恢复画面。
- **移动端触控、Snug 惯性手势与键鼠输入**：进入远控自动切换横屏沉浸视窗，支持四态持久化操控模式（指针 / 触屏直点 / 单指滚屏 / 只读观看）、Snug 双指惯性滚屏、0ms 本地光标即时叠加、可吸附悬浮球控制中心、单窗自适应视口、8 分支白话链路诊断与内置紧凑 PC 虚拟全键盘，同时支持外接物理键盘（iOS 零双发 `UITextInput` 与应用光标键），失焦或切后台自动释放全部修饰键。
- **内置远控工具箱与统一工作台**：采用与桌面端 / Web 端同源的 Apple HIG 设备指挥卡与 2×2 快捷工具布局，集成原生多标签远程终端（配 6×10 极客全键盘、Emoji 与应用光标支持）、`64 KiB` 流式文件传输（`.nndpart` 断点续传与 `BLAKE3` 校验）、电源与运维以及支持拼音搜索的常用应用微卡片，支持 `ViewOnly` 只读观看模式。
- **免登录直连与同账号免密**：支持局域网 mDNS 发现和 `3+3` 协助口令直连，亦支持登录自建 `nnDesk Server`：手机上报信任（`POST /api/v1/trust/report`）并只读同步账号机器列表（`GET /api/v1/machines`），不注册设备行，冷启动 Vault 即时预热，退出登录时先撤销信任再注销会话令牌。

## 项目结构

| 目录 | 职责与技术栈 |
| --- | --- |
| `rust/` | 共享 Rust 工作区（Edition `2024` / Rust `1.98.1`），包含 `nndesk-mobile-core` 核心运行时与 `uniffi-bindgen` 绑定生成器 |
| `android/` | Android 客户端（Kotlin + Jetpack Compose + Material 3，`minSdk 28` / `targetSdk 35`），通过 JNI / NDK 与 UniFFI Kotlin 绑定调用 Rust 内核 |
| `ios/` | iOS / iPadOS 客户端（Swift 6 + SwiftUI + SwiftPM / `xtool`，`iOS 17+`），按 `NnDeskIOSCore`、`NnDeskIOSMedia`、`NnDeskIOSPlatform`、`NnDeskApp` 分层（详见 [ios/README.zh-CN.md](ios/README.zh-CN.md)） |
| `docs/design-mobile.md` | 移动端 UI / UX 与品牌语义令牌单一设计规范，与桌面端保持同源视觉体系 |

## 平台支持

| 平台 | 最低版本 | 架构与运行方式 |
| --- | --- | --- |
| **Android** | Android 9（API 28） | `arm64-v8a` / `x86_64`，Jetpack Compose + NDK `AMediaCodec` |
| **iOS / iPadOS** | iOS 17 / iPadOS 17 | 真机 `arm64` 与双架构模拟器（`XCFramework`），SwiftUI + `AVSampleBufferVideoRenderer` + `xtool` |

## 快速开始

### 1. 准备同级目录

`rust/Cargo.toml` 通过相对路径 `../../nndesk/crates/*` 直接复用桌面端共享核心库，克隆时请将 `nndesk` 与 `nndesk-mobile` 放在同一个父目录下：

```bash
mkdir nndesk-workspace && cd nndesk-workspace
git clone https://github.com/kongweiguang/nndesk.git
git clone https://github.com/kongweiguang/nndesk-mobile.git
```

### 2. 验证 Rust 共享内核

安装 [rust/rust-toolchain.toml](rust/rust-toolchain.toml) 中锁定的 Rust 工具链（`1.98.1`）：

```bash
cd nndesk-mobile/rust
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

### 3. 构建 Android 客户端

需先准备 JDK 17 与 Android SDK / NDK，并将交叉编译后的 `libnndesk_mobile_core.so` 与 UniFFI Kotlin 绑定输出到 `rust/bindings/jniLibs` 和 `rust/bindings/kotlin`：

```bash
cd nndesk-mobile/android
./gradlew :app:compileDebugKotlin :app:testDebugUnitTest :app:assembleDebug
```

Windows PowerShell 下使用 `.\gradlew.bat`。

### 4. 构建与验证 iOS 客户端

在 macOS 上编译 iOS 真机与模拟器切片并打包 `ios/Frameworks/NnDeskMobileCoreFFI.xcframework`（可用于 Xcode 或 `xtool` 构建）：

```bash
cd nndesk-mobile
./ios/scripts/build_xcframework_macos.sh --release
```

在 Linux 或 WSL2 环境下，可使用宿主 FFI 模式运行 Swift 6 编译与核心测试套件：

```bash
cd nndesk-mobile
./ios/scripts/verify_wsl_swift.sh
```

更多 iOS 架构细节、`xtool` 构建与跨进程实机联调说明见 [ios/README.zh-CN.md](ios/README.zh-CN.md)。

## nnDesk 产品生态

| 仓库 | 定位 |
| --- | --- |
| [**kongweiguang/nndesk**](https://github.com/kongweiguang/nndesk) | 桌面客户端（主控 + 被控）与无头被控服务 `nndesk-host`（Windows / macOS / Linux） |
| [**kongweiguang/nndesk-web**](https://github.com/kongweiguang/nndesk-web) | 官方零安装浏览器纯主控端（纯 Rust/WASM + WebRTC P2P + WebCodecs 硬解） |
| [**kongweiguang/nndesk-mobile**](https://github.com/kongweiguang/nndesk-mobile) | 官方原生移动端纯主控客户端（Android Jetpack Compose / iOS &amp; iPadOS SwiftUI） |
| [**kongweiguang/nndesk-server**](https://github.com/kongweiguang/nndesk-server) | 单二进制自建服务端（SQLite 账号/多端设备簿、内置 Iroh 1.5 加密中继、UDP QAD 与 `/web` 静态托管） |

## 开源协议

nnDesk Mobile 使用 **GPL-3.0-or-later** 协议开源。详见 [LICENSE](LICENSE)、[移动端设计规范](docs/design-mobile.md)、[nnDesk 桌面端](https://github.com/kongweiguang/nndesk)、[nnDesk Web](https://github.com/kongweiguang/nndesk-web) 与 [nnDesk Server](https://github.com/kongweiguang/nndesk-server)。
