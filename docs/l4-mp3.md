# L4：整数 MP3 / Layer III

实现自身的 Layer III 解码，通过 X1 的 Decoder/Resources 静态接入。生产代码 no_std、
无 alloc、无 unsafe、无浮点中转，不链接现成生产解码器，不调用外部进程。
输出交错、右对齐的24位 i32，报告明确标记 `MP3 (lossy)`；输出位宽不代表压缩源无损。

## 支持边界

- MPEG-1 Layer III：32/44.1/48kHz；MPEG-2 LSF：16/22.05/24kHz；
  MPEG-2.5：8/11.025/12kHz。2.5 是公开扩展，不称 ISO 版本。
- mono/stereo/dual/joint，CBR/VBR、全部1410个 Huffman 码字、linbits/count1、scfsi、
  reservoir、长/短/混合块、M/S、强度立体声、alias reduction、IMDCT/overlap、polyphase。
- MPEG CRC 按保护范围校验。ID3v2 前缀按长度跳过（含v2.4 footer长度），不解析标签内容；
  ID3v1 尾部可跳过。前缀总长不要求装入输入窗口，不把 footer 内容校验说成已实现。
- Xing/Info 帧数/字节数校验，已识别 LAME/Lavc/Lavf 版本0扩展及 Tag CRC。
  不应用 ReplayGain；没有可验证的无缝信息时保留正常解码的全部样本。
- 按 LAME 原作者的529样本解码延迟约定，起始裁剪 encoder_delay+529，
  结束裁剪 encoder_padding-529。声明帧数/字节数与实际不符时报错；不丢真实前导静音。
  padding<529 需要额外滤波器尾部排空，当前明确 Unsupported。

拒绝 Layer I/II、free-format、保留字段、不支持的 emphasis/de-emphasis、VBRI 首帧、
损坏 CRC/reservoir/码流以及中途改变版本/采样率/声道。只支持文件开头的 ID3v2，
不扫描重同步或用静音掩盖损坏。其他未知尾部标签不伪装成音频结束。
直接 seek 返回 Unsupported，由原 Core 顺序解码到目标帧，保留合成与 reservoir 状态。

## 工作区

双声道宿主给出以下静态切片，reset 与换曲复用：

| 切片 | 元素数/类型 | 字节 |
| --- | --- | --- |
| PCM | 2304 × i32 | 9216 |
| quant | 1152 × i16 | 2304 |
| spectrum、overlap、hybrid | 各1152 × i128 | 55296 |
| work | 576 × i128 | 9216 |
| polyphase | 2048 × i128 | 32768 |
| reservoir | 2048 × u8 | 2048 |
| scalefactors、intensity_limits | 128、64 × u8 | 192 |
| 合计 | 不含对象与输入窗口 | 111040 |

输入窗口示例2048字节，足够最大规定帧（1441字节）和128字节尾标签；不足时 Resources
报告 CapacityExceeded，不隐含扩容。Lite 还需累计已有 AutoDecoder、AIFC、AAC、ALAC、
M4A moov、路由和 Core 窗口的各份工作区。Q40/i128 小矩阵以准确性优先，尚无真实 MCU
时序或实时性测试；thumb 编译通过只说明编译可移植。

## 验证

- 1410码字及每个截断前缀、独立 linbits/符号/count1，三版本头部/CRC、所有工作区不足。
- 独立公式验证逆量化、四种混合窗/IMDCT/overlap/频率反转、32带合成窗口与跨 granule 状态。
- FFmpeg 只作测试参考：9采样率×单/双声道；另测随机噪声、瞬态、左右独立锯齿、VBR/CBR。
  每声道 RMS <2^-15/sqrt(12)、peak <=2^-14。9001有效帧含257帧真实前导静音，首尾长度保持。
- 自生成 fixture 全块/逐字节/随机切块、重置复用、背压、部分 release、截断、错误冻结。
  150KB ID3 与合法 footer、多标签及 ID3v1 尾标签；损坏 LAME CRC 明确拒绝。
- 真实 Core 顺序定位、X1 桌面 AAC/ALAC/MP3 混排与24位打包输出核对通过。

以下 ISO 电子附录成员在验证前核对官方 MD5 清单及成员 MD5；不随包分发。
`cargo xtask verify-iso mp3` 缺数据直接失败，采用固定对齐，不搜索最佳延迟。

| 向量 | 参考范围与终止状态 | 最大声道 RMS / peak |
| --- | --- | --- |
| l3_10101 | 参考171648帧，对比实际172800帧的同起点前缀；End | 3.100e-8 / 1.192e-7 |
| l3_10206 | 全部248832参考帧；之后原文件有23字节不完整帧，明确 Truncated | 2.414e-9 / 1.192e-7 |
| l3_20248 | 全部222336帧；End | 2.503e-9 / 1.192e-7 |
| l3_25204 | 全部58752帧；End | 7.421e-8 / 4.768e-7 |

l3_10101 多出的1152帧没有配套参考，不据此裁剪生产音频或声称该部分获得 ISO 参考验证。
l3_10206 的错误不得改成 End；完整帧 PCM 与参考吻合，残帧错误另验。
l3_20248 暴露强度立体声最后隐式频带继承条件：仅当前一频带也属于强度区域时继承其位置，
否则使用隐式值。保留针对回归，不根据 FFmpeg 的偏差更改已通过 ISO 参考的实现。
以上是选定向量验证，不是全量 ISO 一致性认证。

原文及生成 ROM 的出处、版本身份和哈希见 [specs.md](specs.md)。

## 验收记录（2026-10-18）

MP3 600秒 libFuzzer：seed37、136817次；其后尾标签预算/前缀计数收紧，
seed39 补充60秒22478次，Lite AAC/ALAC/MP3 组合 seed41 补充60秒35965次。
均比较完整结果、错误明细、标签计数和无缝元数据的整块/随机切块一致性。
最终复核另补 Xing 首帧的 MPEG CRC 校验（除 LAME Tag CRC 外也校验物理保护范围），
独立三版本合法/损坏 CRC 回归和对应 fuzz 种子保留。
修复后 seed43 的 MP3 60秒21406次、seed47 的 Lite 60秒36293次均退出0，
包含正常和损坏的三版本受保护 Xing 种子。

完整 verify_lite.sh 在该修复后通过：89个插件工作区测试和13个上游 X1 回归，
主机 Clippy-Dwarnings、thumb build/Clippy、空/各单 feature 构建、可编译宿主组装例。
默认 Lite 已开启 MP3，宿主仍须显式提供 `.with_mp3(...)` 工作区。
AddressSanitizer 开启；本环境仅因 /proc 限制关闭 LeakSanitizer。
没有运行真实桌面设备、MCU 或数字回录。
