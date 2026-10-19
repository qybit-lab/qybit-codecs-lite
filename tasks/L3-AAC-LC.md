# L3：AAC-LC（M4A / ADTS）

用户批准 Lite 的剩余格式。L2 验收通过后推进；不改冻结的 Decoder/Resources，也不引入生产解码器。
尚未实现完整解码与验收之前，不在 Lite 启用 AAC feature，不把解析器计为 AAC 已支持。

## 实现范围

- MPEG-4 Audio Object Type 2，1024采样帧，mono/stereo；有依据的标准采样率。
- SCE/CPE、长/短窗与分组、11个频谱 Huffman 表及 scalefactor 表、逆量化、脉冲、
  TNS、M/S、强度立体声、PNS、sine/KBD 窗与 overlap-add。DRC 默认不应用，不能静默改增益。
- M4A 的 mp4a/esds/AudioSpecificConfig；共用已验证的 M4A 容器，只解析一次 moov。
  ADTS 从头部取得配置和包边界；配置改变明确拒绝，CRC/多 raw block 在实现并测试前明确拒绝。
- 24位右对齐 i32 是解码输出表示精度，不是“有损源位深”或原 PCM 的无损保证；报告标明 AAC-LC 有损。
- 自行实现纯整数 DSP；不使用运行时浮点、不调用外部解码器、不依赖 C 或生产 decoder crate。
  ROM 可由规范公式离线生成；生成器、规范版本及校验必须保留。

## 明确拒绝

Main、SSR、LTP、SBR/PS（HE-AAC）、ER/LD/ELD/USAC、960采样帧、多于2声道、
耦合通道和未验证的 PCE 布局；不把不支持的工具当作零数据跳过。
音源容器的加密/分片/外部引用限制继承 L2。
实际 PCE 仅支持单个前置 SCE/CPE；双 SCE、非 common-window 强度立体声拒绝。
ADTS 的 MPEG-2 ID、CRC、多 raw_data_block 和 ID3 前缀不启用。M4A 编辑的非整采样结束点继承 L2。

## 工作区

宿主提供输出 i32、量化/频谱区、窗/IMDCT 暂存和跨包 overlap；所有大数组为静态切片。
分组/段与 scalefactor 状态按8组×64带×声道计，由宿主提供切片，不在解码器内分配。
实际合成采用纯整数 radix-2 FFT，保留直接 IMDCT 作为独立数值对照。
每个实例双声道工作区：pcm i32[2048]、quant i16[2048]、spectrum/overlap/time 各 i128[2048]、
short i128[256]、fft i128[4096]、books u8[1024]、scales i16[1024]、TnsFilter[16]、mask u8[512]。
总计183808 + 16×size_of(TnsFilter)字节，64位主机184320字节（180KiB），另加小型状态。
M4A 再加宿主 moov 缓冲和输入窗口；同时安装 ADTS 与 M4A 时两个实例分别计 RAM。
容量不够在格式阶段报错，不降低输出精度；尚无真实 MCU 功能或实时性结论。

## 原文

- ISO/IEC 14496-3:2001：Part1 AudioSpecificConfig；Part4 §4.4语法、§4.5频带表、
  §4.6工具、Annex4.A Huffman。PDF 已取得，SHA256
  `96bc11c0eeac1d2b597f5963428b0a308c872f5f1f0b24574ed5a6f530540edc`。
- ISO/IEC 14496-26:2024 §7.1.2.2.1 RMS/LSB及AAC工具专用测试。
  ISO 官方电子附录 <https://standards.iso.org/iso-iec/14496/-26/ed-2/en/>；
  大型 reference ZIP 只按 HTTP Range 取选定成员，不整包下载/分发。
- ISO/IEC 14496-3:2009 补充来源见 docs/specs.md；PNS 按修正后的实际能量归一化。
  PNS-1/2：Hann DFT、50%重叠，长窗2048、短窗256，逐频带时间均值能量比在±0.4dB内，
  能量的时间标准差比在±0.8dB内。PNS-3：按64采样帧统计能量比，至少91%在±5dB、99%在±10dB。
  依据14496-26 §7.1.2.2.4；不得用普通 RMS 取代这些随机信号检查。

## 验收

1. 每张 Huffman 表的全部码字自检，截断/非法前缀/逃逸幅度上限；独立手写语法和极值测试。
2. 每个 DSP 工具独立参考，长短窗切换、首次窗形、重置 overlap、声道顺序；ROM 与公式检查。
3. FFmpeg 只用于独立参考；实际比较逐通道归一化到 [-1,1] 的输出，不能逐位要求有损解码一致。
   ISO 默认 K=16：RMS < 2^-15/sqrt(12)，最大绝对差 ≤ 2^-14；不能为了通过改成低精度标准。
   ISO 正式向量按其指定测试法；PNS 使用其 PNS-1/2/3 方法，不能直接逐样本 RMS 或删除该用例。
4. 延迟/填充只按明确容器元数据去除；没有信息的 ADTS 不凭空剪开头静音，不声称无缝信息齐全。
   M4A seek 需处理 MDCT/PNS 的前滚状态；不能直接跳目标包后使用零 overlap 冒充准确定位。
5. qy-testkit 全块/逐字节/随机切块输出位相同（同一实现的确定性），包括坏输入前缀、reset、
   背压、容量不足和定位降级；真实 Core/桌面混排与资源/有损报告。
6. fmt、主机测试/Clippy-Dwarnings、thumb build/Clippy、600秒 fuzz 后才接入默认 Lite。
   未实测真实硬件/时序明确注明。

## 2026-10-17 验收结果

实现与选定 ISO 测试记录见 `docs/l3-aac.md`，可复现脚本 `cargo xtask verify-iso aac`。
主机/MCU 编译与 Clippy、X1 测试、600秒 AAC fuzz 和各60秒 AAC/Lite 补充 fuzz 已通过。
默认 Lite 启用 AAC，下一张任务卡 L4 MP3；没有真实 MCU 或设备端保真结论。
