# L9：M4A 接入与依赖地址迁移验收

日期：2026-10-24。任务卡：[L9](../tasks/L9-M4A-MIGRATION.md)。

## 依赖与路径

根工作区和独立 fuzz 工作区均改为
`git = "https://github.com/qybit-lab/qybit", tag = "v0.1.0"`，并分别执行 `cargo update`。
新地址的 tag 仍指向 `5e9a9fc075d1db84991913cd94bfc20604d18941`。
两个 Cargo.lock 均不再引用旧地址；发行工具的固定源校验和清单地址同步迁移。

M4A 的原生跳转、容器认领和应用组装已在 L7 实现，本轮按新依赖重新验证：

- `Mp4Decoder::take_jump` 跳过索引之前的 mdat，验证原始 moov 后回到音频数据；
  LiteDecoder 将 ID3 前缀加回绝对偏移，DesktopDecoder 转发请求。
- `identify` 认出容器即返回 `NeedMore { container: true, .. }`，路由立即交给容器，
  不要求尾置索引先进入路由窗口；子编码仍由后续配置检查决定是否支持。
- `LiteFormats` 提供资源、解码器、Probe、格式及扩展名；
  CLI/GUI 分别调用上游 `qybit::run(LiteFormats)`、`qybit_gui::run(LiteFormats)`。
- 正式播放、CLI decode 和文件信息读取使用原始文件；FastStartSource 仅保留作兼容/测试参考。

## MCU 的 J、k 声明

适用范围为当前支持的单音轨、顺序媒体布局；不包括分片 MP4 或需要倒序读取的媒体布局。

| 布局 | 首次输出前的 J | 每个数据输入单元前的 k |
| --- | --- | --- |
| moov 在音频数据之前 | 0 | 0 |
| moov 在音频数据之后，索引前有 N 个 mdat | N + 1 | 0 |

尾置布局的 N 次前跳及 1 次回跳都属于文件头阶段，解析跳转不推进播放帧位置。
通常 N=1，因此 J=2；不能把 2 声明为任意 M4A 文件的上限。
板级根据接受的文件范围，将最大 N+1 填入 `qy_host_embedded::Load::header_jumps`，
`unit_jumps` 填 0，`jump_us` 填实际存储介质定位一次的最长耗时；
读取、解码和打开时间也须由板级测量。首次输出前超过预算时，上游报告
`Notice::JumpBudgetExceeded`，不能继续将这份预算视为足够的实时性保证。
已有嵌入式仿真为单 mdat 文件声明 J=2、k=0、虚拟 jump_us=100；该数值不是硬件测量。

新增回归在真实尾置 ALAC 文件的音频区之后插入 0/1/3/7 个空 mdat，
不改动样本偏移和音频包；用 qy-testkit 执行整块、逐字节、随机分块和识别检查。
实际观测 J=2/3/5/9，前置文件 J=0；全部 k=0，PCM 与独立参考逐样本相同。

## 本地软件验收

使用 Rust 1.97.0，FFmpeg 仅作测试参考；设置 `QY_FFMPEG_REQUIRED=1`，避免参考测试静默跳过。

| 检查 | 结果 |
| --- | --- |
| `cargo test --locked --workspace` | 98 项通过，0 失败；包含 ALAC/AAC 契约、识别、分块、reset、桌面/嵌入式仿真和应用集成 |
| 真实 ALAC 前置/尾置 moov | 16/24 位、单/双声道、44.1/192 kHz，独立参考逐样本一致 |
| 真实 AAC-LC 前置/尾置 moov、ADTS | 单/双声道，保留既有独立参考误差门槛 |
| MCU 跳转预算回归 | 前置、尾置和多个 mdat 的实际 J/k 与声明一致 |
| `cargo fmt --all -- --check` | 通过 |
| 工作区所有目标及 GUI 的 Clippy `-D warnings` | 通过 |
| 可移植 codec/Lite 的 thumbv7em-none-eabihf 构建及 Clippy | 通过 |
| 空特性及 base/aifc/alac/aac/mp3/wav/flac/aiff 单特性 MCU 构建 | 通过 |
| assemble、CLI 和 GUI 二进制构建 | 通过 |
| CLI smoke | 28 个独立参考用例通过，损坏输入被拒绝 |
| 独立 fuzz 工作区 `cargo check --locked` | 通过；本轮未重新执行长时间 fuzz |

测试使用真实 Core 和原生 M4A 跳转路径；真实声卡输出、Windows 原生运行、GUI 窗口及 MCU
硬件实时性本轮未运行。GitHub CI 的结果另以对应提交的 Actions 为准。

## 主仓库需求

没有发现阻塞 M4A 的接口缺口，不需要修改核心或升级其接口。
已知非阻塞建议为 CLI 帮助中的程序名，可作为兼容补充纳入 0.1.1；
以后若发现破坏性接口需求，单独记录为 0.2.0，见 [主仓库补充建议](upstream-requests.md)。
