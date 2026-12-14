# QyBit Lite Codec Plugins

仓库：<https://github.com/qybit-lab/qybit-codecs-lite>。

当前版本为 **v0.2.0**（MP3 提速、精确定位、尾部标签与可选 f32 输出，含一项破坏性修改），见 [更新记录](CHANGELOG.md)。首个正式源码版本 v0.1.0 见 [发布说明](docs/releases/v0.1.0.md)。

自有纯 Rust 的 ALAC/M4A、AAC-LC/M4A/ADTS、MP3 解码插件库。
Windows、Linux与嵌入式宿主共用同一套源码；系统I/O与设备适配由宿主负责。
所有基础 crate 通过 `git = "https://github.com/qybit-lab/qybit", tag = "v0.2.0"` 依赖同一提交 `284624b59243c5242a015b565de38d5da2b7a756`；
不修改或复制 Core、基础解码器、设备后端与界面。生产解码路径 no_std、无 alloc/unsafe；桌面组装使用 std。

## 作为插件库使用

本仓库采用编译期接入。插件本身不必生成EXE，也不需要按Windows/Linux维护两套源码。
宿主引用插件库，在各自构建时链接；当前没有复制到插件文件夹即可加载的DLL/SO协议。

在宿主的 Cargo.toml 中固定插件版本：

```toml
[dependencies]
qy-codecs-lite = { git = "https://github.com/qybit-lab/qybit-codecs-lite", tag = "v0.2.0" }
```

桌面完整组装使用同仓库、同tag的 `qy-codecs-lite-desktop::LiteFormats`；
最小CLI示例及GUI接入见 [发布说明](docs/releases/v0.1.0.md)。构建者需要具有两个Git仓库的访问权限。

| 目录 | 用途 |
| --- | --- |
| `crates/qy-codec-alac`、`qy-codec-aac`、`qy-codec-mp3`、`qy-codec-mp4` | 可移植解码与容器解析 |
| `crates/qy-codecs-lite` | 按feature组合格式的插件库 |
| `crates/qy-codecs-lite-desktop` | 桌面LiteFormats、文件信息与工作区组装 |
| `apps/qybit-lite` | 可选CLI/GUI应用入口，用于集成验证和直接播放 |

```sh
# 只构建插件库
cargo build --locked -p qy-codecs-lite
# 嵌入式目标，需先安装该Rust target
cargo build --locked -p qy-codecs-lite --target thumbv7em-none-eabihf
```

接入示例见 `crates/qy-codecs-lite-desktop/examples/assemble.rs` 和 `apps/qybit-lite`。
下面的播放器与运行包均为可选内容；真实硬件验收边界见 [支持范围](docs/support-matrix.md)。

## 可选：构建和使用播放器

### 可选应用与运行包

本次GitHub正式发布提供源码ZIP/tar.gz，不附加播放器二进制包。
CI会构建Windows x86_64与Linux x86_64的可选应用ZIP；取得或自行生成运行包后：

- Windows：双击 `qybit-lite-gui.exe` 添加音乐；命令行在 PowerShell 中运行 `.\qybit-lite.exe --help`。
- Linux：运行 `./qybit-lite-gui`；命令行为 `./qybit-lite --help`。GUI 需要 X11/XWayland 与系统字体。
- 查看包内 `开始使用.txt`、`SUPPORTED.md` 和 `manifest.json`，确认平台、格式范围和固定依赖。

运行不需要 Rust 或 FFmpeg，也不需要把插件目录放入另一个播放器。
Windows与Linux的CI均完成CLI参考核对，GUI完成构建和模型测试。
原生GUI窗口、真实声卡与MCU硬件验收尚未完成；最新验证边界见 [发布说明](docs/releases/v0.1.0.md)。

### 从源码构建

本项目是独立 Cargo 工作区，任意目录均可检出，不必放进 QyBit 主仓库。
GitHub源码归档解压后，在包含Cargo.toml的根目录运行。安装 Rust 1.97.0 后：

```sh
# 命令行
cargo build --locked --release -p qybit-lite
# 命令行与原生 GUI
cargo build --locked --release -p qybit-lite --features gui --bins

# 查看参数、解码到 WAV、直接播放
./target/release/qybit-lite --help
./target/release/qybit-lite decode music.m4a music.wav
./target/release/qybit-lite list-devices
./target/release/qybit-lite --device "设备ID或hw设备名" music.m4a
./target/release/qybit-lite-gui
```

Linux 发行版按主仓库要求使用 musl 静态目标（上面的本机默认目标可用于开发验证）：

```sh
rustup target add x86_64-unknown-linux-musl
cargo build --locked --release -p qybit-lite --features gui --bins --target x86_64-unknown-linux-musl
# 程序在 target/x86_64-unknown-linux-musl/release/
```

Windows 对应程序名为 `qybit-lite.exe` / `qybit-lite-gui.exe`，路径在 `target\release\`。
播放器是编译期静态组装；把源码目录放在既有播放器旁边不会自动加载。
最终用户只需运行为其系统编译的程序。构建首次下载依赖需要网络，播放完全本地，不调用 FFmpeg。
CLI/GUI 复用官方主体及原有选项、严格输出规则和硬件能力拒绝；不重采样，不静默降低精度。

## 格式与边界

| 层 | 当前范围 |
| --- | --- |
| 基础（上游维护） | WAV（整数/浮点、8位、EXTENSIBLE、RF64/BW64）、FLAC、AIFF/AIFF-C 未压缩 |
| Lite（本仓库） | ALAC/M4A 16/20/24/32位单/双声道；AAC-LC/M4A/ADTS 1024帧单/双声道；MP3 MPEG-1/2 LayerIII及2.5扩展、CBR/VBR单/双声道 |
| Full（规划） | Lite加HE-AAC v1/v2、WavPack整数无损、APE、Ogg Vorbis/Opus、DSF/DFF；尚未实现，DST另卡 |

M4A 的前置与尾置 moov 均在解码器内解析。尾置索引使用 E6 `take_jump`：跳过 mdat、读原始 moov、
回到原始音频区；不重写文件或音频包，不依赖桌面包装器。文件头识别返回 `container: true` 时即转交，
不等待大索引进入路由窗口。容器可识别不表示任意 MP4 子编码均支持；初期要求 ftyp 为第一个 box，
不支持分片 MP4、多音轨选择及外部媒体引用。损坏输入明确失败。

尾置 moov 需要可定位存储；不可定位源由 Core 报随机读取失败，不反复重新打开。
前置索引和顺序媒体布局仍可顺序解码。`FastStartSource` 保留作兼容/测试对照，正式应用不使用它。
AAC 的直接用户定位仍由 Core 顺序解码准确回退；本轮不新增有损格式的快速定位算法。

AAC仅LC，不支持HE/SBR/PS、960帧、多声道；MP3不支持LayerI/II、free-format、VBRI及未实现的emphasis。
可信LAME信息精确裁剪，全零delay/padding表示未知，正常解码并保留音频。
AAC/MP3的输出位数是解码精度，报告以结构化字段标记有损；ALAC及基础保持无损语义。

Lite/Full指格式数量，不指RAM等级。AAC/MP3算法工作区仍约110–180KB；桌面格式集合为各启用格式、
容器索引及播放/Probe分别取得工作区，总资源另计。真实MCU实时性与硬件bit-perfect未实测。

## 接口与验证

`qy-codecs-lite` 为可移植静态组合解码器，按需启用各格式；
`qy-codecs-lite-desktop::LiteFormats` 实现上游 Formats，统一工作区、Probe、扩展名和格式列表。
`apps/qybit-lite` 只用 `qybit::run(LiteFormats)` / `qybit_gui::run(LiteFormats)` 启动。
其他宿主可调用 `desktop_decoder()`，或按原 assemble 示例自行提供静态工作区。

```sh
# 安装 clippy/rustfmt、thumbv7em-none-eabihf 与 FFmpeg 测试工具后
bash tools/verify_lite.sh
cargo xtask help
cargo xtask seed-base

# 检查已构建的发行 CLI，生成、复核发行包
cargo xtask smoke target/x86_64-unknown-linux-musl/release/qybit-lite
cargo xtask package x86_64-unknown-linux-musl
cargo xtask verify-package dist/qybit-lite-0.1.0-linux-x86_64.zip
```

FFmpeg仅用于独立测试参考。原Python工具已迁为Rust xtask；ROM生成还需要pdftotext。
主仓库生成的基础回归夹具以测试快照保存在 `tests/fixtures/base`，来源、tag和哈希见 SOURCE.json，
不携带基础格式的解码实现；因此独立检出也能运行回归，不依赖相邻源码目录。
标准原文、ISO原向量和派生PCM不随包分发。

依赖地址迁移、M4A复核与MCU的J/k声明见 [L9](docs/l9-m4a-migration.md)。
当前发行与验证见 [L8](docs/l8-release.md)，接口接入见 [L7](docs/l7-application.md)，资源及子格式细节见
[L2 ALAC](docs/l2-alac.md)、[L3 AAC](docs/l3-aac.md)、[L4 MP3](docs/l4-mp3.md)。
历史L5/L6/L7记录只描述当时基线；L7的Windows未链接状态已由L8补齐。

许可证为 MIT OR Apache-2.0，见 [LICENSE-MIT](LICENSE-MIT) 与 [LICENSE-APACHE](LICENSE-APACHE)。
已有第三方材料保留各自的许可和来源说明。
