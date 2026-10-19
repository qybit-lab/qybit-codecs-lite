# L2：ALAC/M4A 增量

> 当前尾置索引和应用接入已改为 v0.1.0 的 take_jump，见 [L7](l7-application.md)；下文保留原阶段记录。

基线 `d4cc21f940b36ecd262d355874f09e39f0bdd408`。纯 Rust 独立实现；不修改已有核心、
播放器或官方解码器。规范来源见 [specs.md](specs.md)，完整范围见任务卡。
L2 已验收；不能据此声称 AAC/MP3 已完成。

## 支持边界

- ALAC v0：16/20/24/32位，mono/stereo，原样/压缩包，自适应 Rice 和零游程、
  LPC 系数更新、31阶/附加积分、低位移出与整数立体声反矩阵。交错右对齐 i32，没有浮点中转。
- 普通 ISO BMFF/M4A：单音频轨，32/64位 box、stco/co64、stsd/stts/stsc/stsz，
  自包含数据引用。只接受能可靠映射到采样点的1倍速单段编辑；不猜测声道布局。
- `AlacDecoder = Mp4Decoder<AlacPackets>` 是 sans-I/O 流式实现，保留前置 moov。
  尾部 moov 由可选 std `FastStartSource` 在可定位源上虚拟前移；原文件不变、音频包不变。
  嵌入式/不可定位流需预先 faststart，不能把桌面适配误当成 MCU 已支持尾部索引。
- 加密、分片、多个音频轨、外部数据引用、未知布局、非1倍速编辑明确拒绝。
  当前直接 seek 限于已知当前 mdat；其余情况返回 Unsupported，由 Core 顺序解码到目标。
  size=0 的开放 mdat 可解码，但直接 seek 同样降级。

## 宿主工作区与接入

```rust,ignore
let packets = AlacPackets::new(alac_pcm, alac_planar_i64)?;
let m4a = LiteMp4Decoder::new(
    Mp4Packets::new().with_alac(packets), moov, input_window_bytes,
)?;
let lite = LiteDecoder::new(builtin).with_mp4(m4a);
// 桌面：DesktopDecoder(lite) -> HostResources::with_decoder。
// 尾部 moov：FastStartSource::new(source, separate_moov_workspace)。
```

完整可编译启动示例为 `qy-codecs-lite-desktop/examples/assemble.rs`；实际 Core/播放器测试另列。
所有大缓冲来自宿主静态切片，重置复用；没有每首曲目增长的分配。桌面适配允许 std，
其 moov 大缓冲由宿主提供并在 reader drop 时回收；小型 Arc/Mutex 是宿主侧所有权管理。

设最大帧长 F、声道 C、最大压缩包 B、moov 内容 M：

| 工作区 | 最低需求 |
| --- | --- |
| ALAC 输出 i32 | F × C 个元素 |
| planar/残差 i64 | F × C 个元素 |
| M4A 元数据 | M 字节，表直接引用保留数据 |
| Core 输入窗口 | max(16, B) 字节，压缩包整包提交 |
| 可选 FastStartSource | 完整 moov（含 box 头），单独一份 |

测试/示例 F=4096、C=2、M/输入窗口各65536字节：ALAC 两个样本工作区合计96KiB，
加元数据和输入窗口为224KiB；启用尾部适配再加64KiB。尚未计入基础 codec、
队列、对象和调用栈。只是宿主配置，不是格式上限，也不是 MCU 实时能力承诺。
组合后的 Core 窗口取所有解码器需求的最大值；桌面示例的既有 FLAC 配置使其约为2MiB，
不能把上述 ALAC 单独预算当作整个 Lite 的内存需求。
超出资源通过 Resources 给出所需帧数或字节数，不降精度或静默改格式。

## 验证内容

- 独立 FFmpeg 输入：16/24位 × mono/stereo × silence/sine/random，9001帧；输出逐样本一致。
- 随代码提供8组4607帧 golden：16/24位 × mono/stereo ×44.1/192kHz，前置/尾部 moov，
  独立原始 PCM 和生成清单。前4096帧连续波形，尾511帧伪随机，包含压缩与原样包。
- 手写包：16/20/24/32位极值、移出的0/8/16低位、立体声矩阵、附加积分/31阶、
  手算自适应 LPC（含 quant=0）、零游程、部分 release、完整包前不发布 PCM。
- 手写小 M4A：32/64位各层 box、stco/co64、所有截断点、精确编辑与不支持的半采样点编辑；
  固定大小 stsz 声明 u32::MAX 包仍能按表解析和定位，不逐包迭代。
- qy-testkit：整块/逐字节/随机分块、错误前完整帧、reset、seek 各包边界/末尾；
  背压不消费输入、错误粘滞与明细不变、元数据与 PCM 容量不足。
- 真实 Core：1/17/65536字节读、零长度短读、部分输出、格式切换、直接 seek 和 I/O seek
  失败后的重开顺序降级，输出与独立样本一致。
- 桌面 X1：前/尾 moov 混排经过真实 Engine、pack、队列与渲染循环，比较有效字节和欠载计数。
  虚拟读取器的随机定位、前置布局不改字节、工作区回收，以及 stco 溢出拒绝均有回归。

## 修复的边界错误

1. stsd body 长度为0时不能读取下一 box 并对长度做无符号减法；先核对每个必需字段的 span。
2. 开放 size=0 box 的“直到EOF”哨兵不能按每次读量递减，否则分块改变结果。
3. 固定包大小的巨大样本数不展开扫描；按 stts/stsc 的段计算 seek，变量表循环受真实表长度约束。
4. elst 的电影时钟不能通过 floor 静默裁掉非整数采样末尾，按上述范围拒绝或截到实际媒体末尾。

## 2026-10-17 验收结果

- L2 完成时插件工作区49项测试通过（含独立 FFmpeg 参考）；另13项上游 X1/示例回归离线通过。
- Rust1.88.0：fmt、主机 Clippy-Dwarnings、thumbv7em-none-eabihf build/Clippy，
  空 feature、仅 aifc/alac/wav/flac/aiff 各种构建均通过。可重复脚本 `tools/verify_lite.sh`。
- ALAC/M4A：libFuzzer **601秒 / 582,374次**，seed17、max_len65536、单例超时3秒，退出0。
  全样本、格式、错误和错误明细同时比较 whole 与随机切块，没有削弱断言。
- 尾部 moov 源适配：libFuzzer **61秒 / 2,321,427次**，seed19、max_len65536，退出0。
- cargo-fuzz0.13.2、libfuzzer-sys0.4.10、nightly2026-10-17，AddressSanitizer开启。
  本环境仅关闭不能访问线程状态的 LeakSanitizer（detect_leaks=0），不关闭地址检查。
- 早期重定向日志没有完整保留末尾；最终验收按直接捕获的标准输出记录，不把未完整保存的次数相加。
  短超时诊断未发现可复现的解码卡死，最终完整运行正常结束。

未运行真实 DAC、真实 MCU、栈峰值/长期吞吐/板级时序；不得据构建或内存仿真宣称实物 bit-perfect。
