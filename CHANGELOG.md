# 更新记录

## 0.2.0 — 2026-12-14

含破坏性修改（`qy_codec_mp3::Buffers` 的元素类型，见下）。使用 Git tag `v0.2.0` 接入；上游 qybit 同为 `v0.2.0`。

- MP3 解码提速约 7.8 倍：样本改为 i64 Q40 存放、乘积在 i128 中精确累加后只舍入一次，IMDCT 与多相矩阵利用核函数的精确对称性，系数全零的子带跳过 IMDCT（[docs/l4-mp3.md](docs/l4-mp3.md)“定点与快速变换”）。选定 ISO 向量全部通过且误差持平或略降，与原实现相差至多 1 LSB（24 位）。
- **破坏性**：`qy_codec_mp3::Buffers` 的 `spectrum`、`overlap`、`hybrid`、`work`、`polyphase` 由 `&'static mut [i128]` 改为 `&'static mut [i64]`，双声道工作区由 111040 字节降为 62400 字节。用泛型分配函数（如 `leak(n)`）的宿主无需修改。
- MP3：超过满幅 2^23 倍（+138 dBFS）的反量化值改为明确报 Malformed（此前解出必然削波的波形）。
- MP3 可选 f32 输出（`FrameDecoder::with_output(Output::Float32)`）：内部仍为整数运算，只在最后一次转换，保留超过满幅的样本；默认 24 位整数输出改为统计被截到满幅的样本数（`clipped_samples()`），不再无声截断。
- MP3 音频之后的数据：有 Xing/Info 帧数时解满即结束、不读取其后数据（APE、Lyrics3、ID3v1、填充等），桌面报告注明“未读取，样本不受影响”；没有帧数时按格式定义跳过带头部的 APEv2、Lyrics3 v2、ID3v1 与零填充。此前这些文件在音频解完后报 Malformed。仍不做中途重同步。
- MP3 编码器填充小于 529（FFmpeg 剪切或转封装后常见）不再整首 Unsupported：解到可解出的最后一个样本，差额由 `tail_shortfall()` 报告，不补出这段。
- MP3 精确定位（此前 Unsupported，由核心顺序解码）：只解析帧头到目标前若干帧，再解码这些帧重建比特储备与滤波器状态；状态未收敛时回退为从第一个音频帧完整解码。结果与从头解码逐样本相同；60 秒文件定位到第 55 秒约 0.7 ms（顺序解码约 215 ms）。组合层转发 MP3 的定位并计入开头 ID3 的长度。
- 上游依赖改为 qybit 的 tag v0.2.0（284624b），根与 fuzz 锁文件同步；发布检查 `xtask package` 相应要求 v0.2.0。

## 0.1.0 — 2026-10-24

首个正式插件源码版本，使用 Git tag `v0.1.0` 接入。

- 提供自有 Rust 的 ALAC/M4A、AAC-LC/M4A/ADTS、MP3 解码器及必要的 M4A 容器解析。
- 可移植解码路径为 no_std，无 alloc/unsafe；Windows、Linux 和嵌入式宿主共用源码。
- 前置、尾置 moov 均走原生 take_jump；容器识别采用 container: true。
- 提供 LiteFormats、Probe 和可选 CLI/GUI 薄入口，复用主仓库应用与设备后端。
- 主仓库依赖固定为 qybit-lab/qybit 的 v0.1.0（5e9a9fc），根与 fuzz 锁文件同步。
- MCU 预算声明为：前置索引 J=0，尾置索引 J=索引前 mdat 数+1，数据阶段 k=0。
- 98 项工作区测试、28 项 CLI 参考核对及 Linux/Windows/fuzz 六项 CI 全部通过。

完整支持范围及拒绝条件见 [支持矩阵](docs/support-matrix.md)，
接入方法与验证边界见 [发布说明](docs/releases/v0.1.0.md)。
真实声卡、原生 GUI 窗口与 MCU 硬件实时性尚未实测；Full 格式包尚未实现。
