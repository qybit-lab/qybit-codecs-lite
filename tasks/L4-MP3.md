# L4：MP3 / Layer III

L3 已验收；按用户批准继续 Lite 剩余 MP3。冻结 X1 Decoder/Resources，不改核心或设备代码。
未完成实际解码与以下验收前，不创建默认 MP3 feature，不将头部解析计作支持。

## 范围

- MPEG-1 Layer III：32/44.1/48kHz、mono/stereo/dual/joint、CBR/VBR、bit reservoir、
  全部 Huffman 码本/linbits/count1、scfsi、长/短/混合块、M/S、强度立体声、alias reduction、
  IMDCT/overlap 和32带合成。CRC 正确校验；错误不以静音掩盖。
- MPEG-2 LSF 16/22.05/24kHz；MPEG-2.5 8/11.025/12kHz 按原作者公开扩展文档单独标明，
  不把2.5称为 ISO 标准。分别验证配置、scalefactor分区、强度参数和频带。
- ID3v2 前缀按长度安全跳过、ID3v1 尾标签；Xing/Info + 有依据的 LAME delay/padding 无缝信息。
  没有明确元数据不猜测音源静音或编码器延迟；seek 保留 reservoir/滤波状态，初版采用 Unsupported
  由 Core 准确顺序解码定位。输出24位右对齐 i32，报告标记 MP3 (lossy)。
- 无现成生产解码 crate、C/C++/FFI 或外部进程；运行时纯整数，ROM 由规范离线生成。

明确拒绝 Layer I/II、free-format、保留字段、损坏 reservoir、帧中途改变版本/采样率/声道，
加密、未定义标签、未实现的 emphasis/de-emphasis；不修复或掩盖损坏帧。

## 依据与工作区

先取得并校验实际包含所需附件的原文，出处、版本/草案身份与 SHA256 见 docs/specs.md。
此前 SRS 的46页 PDF 仅正文，缺附录，不能把它误称完整标准；学校镜像183页 CD草案仅用于
带表/合成窗口，与 Sieler/Sperschneider 原作者1997 Issue1.2逐项交叉检查。
有疑点时核对原作者原页与独立公式/官方参考，不依据生产解码器实现猜表。
SRS 46页正文也标有 CD/DIS 身份，不把文件名1993当成完整出版版。
工作区由宿主给静态切片：reservoir字节、量化值、频谱、重排暂存、MDCT overlap、
polyphase shift register、PCM、scalefactor/side-info；容量固定后在本卡和资源文档写明。
纯整数直接小矩阵优先正确性，未做 MCU 实时性结论。

实现后固定的双声道切片预算111040字节（2026-12-14 改为 i64 存放后为62400字节），另加小型状态和输入窗口（示例2048字节）。
每块元素数与类型见 docs/l4-mp3.md；容量不足明确拒绝，不以减少解码精度适配。

## 验收

1. 头部/CRC/side-info/码本独立手写、全部码字和截断前缀；边界、整数极值和不支持输入。
2. 每个 DSP 步骤对照独立公式；不通过降低位数、改用浮点中转或修改门槛让结果通过。
3. FFmpeg 仅测试参考；各通道归一化 RMS <2^-15/sqrt(12)、peak <=2^-14；
   选定 ISO 官方 MPEG1/2 测试向量与参考 PCM，验证其声明的工具与数值。
4. 整块/逐字节/随机分块相同，reset/背压/容量拒绝/出错冻结；真实 Core 定位降级和 X1 混排。
5. LAME 首尾裁剪按已验证元数据，文件尾帧数/填充不足时明确错误，不剪源前导静音。
6. fmt、主机 Clippy/测试、thumb build/Clippy、600秒 fuzz 后启用默认 Lite。
   最终报告明确测试范围与未实测硬件，不能称全量 ISO 认证。

## 2026-10-18 状态

已完成本卡范围并启用默认 mp3 feature。实际支持边界、111040字节工作区、
选定 ISO 向量结果与源文件残帧/参考长度差异、fuzz及验证记录见 docs/l4-mp3.md。
89项插件工作区测试与13项上游 X1 回归、主机/MCU构建与 Clippy 全部通过。
初次600秒 fuzz通过，最终 CRC 修复后又完成解码器和组合层各60秒 fuzz。
不以直接定位占位：seek 明确 Unsupported，由 Core 顺序解码保留准确状态。
2026-12-14：改为精确直接定位（帧头计数 + 预滚，状态未收敛时回退为完整解码），见 docs/l4-mp3.md。
无真实硬件验收；Full 另立任务，未作为本卡已完成内容。
