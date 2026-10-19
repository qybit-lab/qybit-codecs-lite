# Lite 增量对齐 X1

> 历史记录：本文件描述旧交付/cc345f5阶段。当前使用上游f472a07的F4/F5/E1，基础实现不再随插件分发，当前接口与结果见 [L6](../docs/l6-current.md)。

原L1基线：`d32392448159c5b7a076db9fd35209d1ec55d2ef`（2026-10-17）。
L5已将AIFC实现和COMM路由迁入主仓库基础层，当前组装边界见
[基础格式](../../docs/base-formats.md)及[L5](l5-review.md)；后文L1资源和测试记录保留历史含义。
对照：仓库根目录 [X1 任务](../../tasks/X1.md)、[扩展契约](../../docs/x1-extensions.md)。
本轮用户明确要求开发并改写 Lite，覆盖根规则中先前的“暂不做格式插件”范围决定。

## 接口与依赖

| X1 要求 | Lite 的接入 |
| --- | --- |
| Decoder + Resources、宿主工作区 | 基础BaseDecoder与插件LiteDecoder；reset复用，release按帧 |
| 静态组装、保留原解码路径 | BaseDecoder选择AIFC与AutoDecoder；Lite仅增加ALAC/AAC/MP3路由 |
| 完整方法转发 | decode / format / pcm / release / reset / seek / seek_request 与 Resources 四方法 |
| 桌面 Diagnostics | 单独的 DesktopDecoder 新类型；失败与跳过标签信息转发到报告 |
| 公共构造 | HostResources::with_decoder；不修改 qy-core、qy-player 或现有 codec |
| 共享契约工具 | qy-testkit 仅为 dev-dependency；测试参考与格式边界保留 |
| MCU 编译 | 基础、ALAC/AAC/MP3/MP4及Lite逐项no_std构建；桌面适配为std |

生产解码器依赖链只用本项目的格式实现；没有第三方生产解码器、FFmpeg 调用或链接。
桌面播放器通过原有 rtrb 使用成熟队列，属于宿主边界。qy-ext-demo 只作 dev-dependency，
复用其内存音源和定时假设备，没有把示例 QYT1 作为生产格式。

## 组装示意

宿主启动时准备好 `aifc_pcm`、已配置的 `auto` 与 `prefix`（均一次性取得），然后：

```rust,ignore
let aifc = AifcDecoder::new(aifc_pcm)?;
let base = BaseDecoder::new(aifc, auto, prefix)?;
let lite = LiteDecoder::from_base(base);
let window = lite.required_window();
// 桌面；适配层可以使用 std，格式库仍保持 no_std。
let decoder = DesktopDecoder(lite);
let resources = HostResources::with_decoder(decoder, window, profile)?;
// 交给现有 play / play_source / play_with。
```

可编译的启动组装位于 `qy-codecs-lite-desktop/examples/assemble.rs`，实际播放测试位于
`qy-codecs-lite-desktop/tests/desktop.rs`；不要把上述省略了宿主
资源准备的片段当成完整应用。MCU 则直接把 lite 交给 Core::with_window，再按 X1 的公开
Engine / qy_host_embedded::Player 接口组装；它不需要 Diagnostics，也不依赖桌面 crate。

## 资源边界与取舍

路由不能仅用前4/12字节：AIFC/NONE 与扩展共享容器签名。为了保留完整原始容器校验且不修改
已有解码器，组合层暂存到 COMM 结束的原始字节。没有追加/增长分配，容量完全由宿主指定。
不足时当前已声明块的结束偏移作为 `required`，它是下一步至少需要的容量，后续块仍可能要求更多。
Resources::InputUnit 的 unit 明确标为 `AIFF-C / routing prefix`；并非声称 Core 的输入窗口不足。

RAM = AutoDecoder 的全部既有工作区 + 4 × AIFF-C PCM 字数 + prefix 字节数 + 对象开销。
不是把“Lite”解释为固定小内存配置。需要更低 RAM 且已知格式时可直接选择 AifcDecoder，省去路由缓冲。

直接解码器要求连续输入窗口至少278字节（或一整帧，以较大者为准）；组合层取与 AutoDecoder
要求的最大值。PCM 至少一整帧：1/2/3声道 ×（fl64 为2字，其他为1字）。

## 嵌入式功能仿真

`qy-codecs-lite-desktop/tests/embedded.rs` 仅作为测试宿主（不作为 MCU 生产依赖）：
使用公开接口组装同一个 LiteDecoder、Core、Engine、静态队列、Player 与 Feeder。
内存 Storage 和虚拟 DMA 是模拟部分；解码、调度、pack 与搬运计数是真实路径。
测试覆盖扩展/NONE/WAV/FLAC 混排、暂停恢复、坏曲跳过、直接定位及存储不支持定位时的顺序降级。
参考字节来自独立样本、FFmpeg 和 libFLAC 夹具；FFmpeg 的 s16→s32 参考按其左对齐定义还原源16位。
模拟时间声明不代表板级实测；该测试使用 Embedded Full 的解码容量并额外提供扩展的 PCM 和头部缓冲。

## 验收范围

- 共享契约 + 独立参考：12种类型/声道组合、零帧、截断、坏头、reset、双向定位与越界定位；
  FFmpeg 作为测试工具生成/解码的全部可支持文件也进入共享契约。
- 专项测试没有删除或减弱；保留完整/部分 release、NeedOutput 背压、错误明细、IEEE 特殊编码、
  1万随机输入、逐字节突变、所有截断点及 Core 的 I/O 定位失败降级和旧代次拒绝。
- 组合层：混合复用、NONE 分派、所有截断点、头部预算不足/增加预算、20KB 的 COMM 前元数据；
  真实 Core 的短读、部分输出、定位和失败降级。
- 桌面：AIFC 扩展/NONE/WAV/FLAC 混排，经真实 Engine / pack / 队列 / 渲染循环逐字节比较，
  检查同格式设备流复用、零欠载、错误明细到达报告。

未运行：真实桌面设备、真实 MCU、板级时序测量。
不能将 no_std 构建或 Core 仿真视为实物验收。上面是 L1 验收范围；后续 ALAC/M4A
增量见 [l2-alac.md](l2-alac.md)、[l3-aac.md](l3-aac.md)、[l4-mp3.md](l4-mp3.md)。Full 尚未创建。
执行命令、结果与 fuzz 数据见 [l1-aifc.md](l1-aifc.md) 和交付包 validation。

## fuzz 发现并修复的错误

加强 fuzz 时同时核对路由、底层错误明细和 ID3 跳过字节计数，发现：AutoDecoder 在截断 ID3
出错后仍可再次处理同一输入；由于 Err 没有 consumed，测试工具的错误后再调用使标签计数按分块方式
出现48/34字节差异。样本与通用错误相同，但诊断会继续改变。
LiteDecoder 在第一次 Err 后锁定错误，直到 reset 不再调用底层解码器，修复诊断变化且不修改上游。
回归 `terminal_errors_freeze_id3_diagnostics_until_reset` 固定24字节触发输入，整块、逐字节、随机
分块都要求 Truncated、实际计数24、重复调用不变、reset 清空；保留加强的 fuzz 断言，没有删掉计数比较。

## L2 接入补充

`LiteDecoder::new` 保持兼容；调用 `.with_mp4` 才装入新格式的静态工作区。
M4A 由 `Mp4Decoder<Mp4Packets>` 一次解析容器，再按 stsd 类型选择已配置的 ALAC 包解码器；
不通过“先用一个解码器失败再换另一个”判断类型。头部 ftyp 仅用于路由，完整 moov/配置仍需校验。
新分支同样转发 Decoder/Resources，报告从 DesktopDecoder 转发失败明细。

可选 `FastStartSource` 是 TrackSource 适配，不是核心的强制定位协议；前置/尾部 M4A 经真实
桌面 Engine 输出相同参考字节，底层源无法定位时明确报错，不伪装成已重排成功。
`qy-codec-alac` 和 `qy-codec-mp4` 都单独 no_std 编译；不把 std 源适配纳入 MCU 生产依赖。

## L3/L4 接入补充

AAC-LC 和 MP3 同样只增加组合分支与宿主工作区，不改冻结接口。
M4A 经 Mp4Packets 选择 AAC/ALAC；ADTS 经 `.with_adts`，MP3 经 `.with_mp3`。
编译 feature 只使类型可用，仍需调用上述方法装入实际工作区；完整启动例见 assemble.rs。
ID3 前缀以有界增量跳过，已有基础格式的偏移和诊断计数保持一致；MP3 的尾 ID3v1
不计入报告的前缀跳过数。不在解码错误后换用其他实现。

真实 Core 测试以37字节短读、17帧部分输出，对 MP3 三个版本在1/1152/4096帧定位，
通过顺序解码保留 reservoir、overlap 和无缝裁剪状态；结果与从头解码的对应后缀逐样本一致。
桌面 X1 混排 AAC/ALAC/MP3，校验同格式复用、换采样率/声道后的打包字节、零欠载与有损报告。
