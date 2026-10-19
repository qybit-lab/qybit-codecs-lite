# L3：AAC-LC 实现与验收

> 当前尾置索引和应用接入已改为 v0.1.0 的 take_jump，见 [L7](l7-application.md)；下文保留原阶段记录。

`qy-codec-aac` 提供 AacPackets、M4A AacDecoder 和 AdtsDecoder，均实现相应的
X1 Decoder/Resources 或包接口。运行时纯整数、no_std、无 alloc/unsafe；FFmpeg、NumPy
及浮点公式只在测试工具中使用。Lite 按 mp4a/alac 样本描述静态选择包解码器，moov 只解析一次。

支持 AAC-LC AOT2、1024采样帧、单声道 SCE / 双声道 CPE、13个标准采样率与 ASC 显式采样率，
长/短窗、sine/KBD、分组、脉冲、11个频谱 Huffman 表、TNS、M/S、强度立体声和 PNS。
前置 moov 的 M4A 可直接流式处理；尾部 moov 由可定位宿主 FastStartSource 虚拟重排。
DRC 元数据可解析但不应用增益。保留真实前导静音，不按音量猜测首尾。

明确不支持：HE-AAC/SBR/PS、Main/SSR/LTP/ER/LD/ELD/USAC、960帧、多于2声道、
耦合通道；PCE 仅单个前置 SCE/CPE，两个 SCE 或其他布局拒绝；非 common-window 的
强度立体声拒绝。ADTS 仅 MPEG-4、无 CRC、单 raw_data_block，不启用 ID3 前缀。
加密、分片、多音轨/外部数据引用及编辑表限制继承 L2。ISO al17_44 的双 SCE 配置明确不支持。

输出是右对齐24位 i32；这是有损解码的输出精度，不代表压缩前 PCM 的无损位深。
Resources 的解码单元标记 `AAC-LC (lossy)`，真实 X1 桌面播放摘要已检查包含这一标记。
M4A 根据 elst/stts 去除有明确信息的编码器延迟和尾部填充；测试覆盖4096及9001有效帧。
电影时钟导致编辑结束位于两个采样点之间且早于媒体末尾时，沿用 L2 明确拒绝策略。
没有无缝元数据的 ADTS 不凭空剪1024或2048帧。M4A AAC seek 返回 Unsupported，
由现有 Core 从头顺序解码到目标位置，保留 MDCT overlap 和 PNS 状态，不伪造零状态的直接定位。

## 数值与集成证据

- 所有1362个 Huffman 码字及每个截断前缀；独立手写 ICS/脉冲/TNS 元数据、转义极值和非法码本。
- 直接 IMDCT 与整数 FFT 对照、独立窗公式、四种窗序列与换窗、逆量化、M/S、强度、PNS、TNS。
- FFmpeg 六组 mono/stereo × 正弦/随机/瞬态文件，逐通道 RMS/最大差采用标准 K=16 门槛；
  整块、逐字节、随机分块、reset、背压和定位降级通过。
- 13个标准采样率的实际 AAC 编码/解码对照，源采样率保持不变。
  16kHz 首块 KBD 用例发现 FFmpeg 6.1 的初始左窗使用 sine；14496-3:2009 §4.6.11.3.2
  明确首 raw_data_block 左右窗形相同。该测试用独立 KBD/sine 公式修正参考的初始左窗，
  不丢任何样本、不调整 RMS/峰值门槛。插件首窗实现保持原样，独立合成测试另验首次 KBD。
- 真实 X1 播放顺序：mono44100 ADTS/前置M4A/尾置M4A → stereo48000 同三种容器 → ALAC；
  校验打包字节、换格式、报告标记与零欠载。未改 Core、播放器或设备后端。
- 每块宿主工作区不足、输入窗口不足、截断、保留扩展/ancillary FIL、SBR 明确拒绝、
  ES descriptor 重复配置、出错后诊断冻结均有回归。

## ISO 选定向量

工具 `cargo xtask verify-iso aac` 在运行前核对 ISO 官方 MD5 清单的 SHA256 及每个成员 MD5，
缺数据直接失败，不以跳过计为通过。获取选定成员用 `cargo xtask fetch-iso`，只读 HTTP Range。
ISO 原向量、标准全文及其解码音频不随源码包分发。

| 向量 | 方法 | 实测结果 |
| --- | --- | --- |
| al00_44 | K16 RMS / peak | 1.7823e-8 / 1.1921e-7 |
| al01_44 | K16 RMS / peak | 1.4974e-8 / 1.1921e-7 |
| al02_44 | K16 RMS / peak | 1.5055e-8 / 1.1921e-7 |
| al18_44 | PNS-1，所有频带均值/标准差 | 最大绝对偏差0.0432 / 0.2649 dB，门槛0.4 / 0.8 dB |
| al19_44 | PNS-2 | 最大绝对偏差0.0305 / 0.0734 dB，门槛0.4 / 0.8 dB |
| al19_44 | PNS-3，64帧能量块 | 93.3567%在±5dB，99.9200%在±10dB，门槛91% / 99% |

前三个 ISO 数据集的压缩轨道比参考 PCM 多2048帧；只对这三组测试显式指定 delay=2048。
PNS 两组 delay=0。这个测试数据集对齐参数绝不用于生产音源裁剪。以上是选定向量通过，
不等同全量 ISO 一致性认证。

## 工作区与移植边界

每个双声道 AacPackets 由宿主提供：i32 PCM[2048]、i16 quant[2048]、
i128 spectrum/overlap/time 各[2048]、short[256]、fft[4096]、u8 books[1024]、
i16 scales[1024]、TnsFilter[16]、u8 mask[512]。总计183808 + 16×size_of(TnsFilter)字节；
64位主机为184320字节，另加解码器的小型状态。M4A 再加 moov 与输入窗口；
同时配置 M4A 与 ADTS 目前各使用一个实例，RAM 需计两份，不共享不可同时借用的静态切片。
所有大缓冲 reset 后复用，无每曲分配。

主机测试/Clippy-Dwarnings、thumbv7em-none-eabihf 编译/Clippy 已运行。
600秒 AAC fuzz：seed29，4,075,184次；补充完整生成 fixture 后 seed31 的60秒回归600,486次；
Lite 的 AAC/ALAC 组合层 seed33 的60秒 fuzz 53,912次，均正常结束、无崩溃或分块差异。
最后一次组合 fuzz 包含严格0..255 scalefactor边界；600秒长跑早于这个边界收紧。
默认 Lite 已启用 AAC；`tools/verify_lite.sh` 的主机测试、Clippy、thumb 编译/Clippy、
空 feature 及各单 feature 编译、X1 上游13个回归全部通过。以上日志保存于交付验证记录。
真实 MCU、DAC、设备时序及实时性尚未实测，不用编译结果代替这些结论。
