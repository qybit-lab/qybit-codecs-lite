# L5：独立审查修复与迁移

> 历史记录：本文件描述旧交付/cc345f5阶段。当前使用上游f472a07的F4/F5/E1，基础实现不再随插件分发，当前接口与结果见 [L6](../docs/l6-current.md)。

输入为d859328交付版，对齐主仓库main cc345f5；按2026-10-19确认的分层实施。
保留冻结X1、精度与损坏音频默认停止策略。本轮不修改Core/设备/CLI/GUI。

## MP3

Lavc/Lavf等封装器可能为非LAME编码器预留LAME形状扩展，但delay与padding均为0。
这对字段现在表示未知，不额外裁剪、不拒绝整曲；仍校验Tag/MPEG CRC、声明帧数与字节数。
原有非零LAME裁剪及真实前导静音验证继续保留。实际libshine单/双声道文件覆盖整块/逐字节/
随机切块，参考解码仅移除非音频Info帧，使参考也不凭未知元数据发明裁剪。

FrameDecoder先确认完整物理帧；此后熵码/scalefactor/reservoir位预算不足归Malformed，
短于声明物理帧长度仍为Truncated。用完整帧中被破坏的part2_3_length与少一字节的文件
独立区分，保留错误粘滞与reset回归。若损坏头部本身虚报长度，无法保证仅凭EOF识别损坏原因，
仍按声明物理范围分类；不宣称能区分所有截断与头部损坏。

## AAC相位依据与48组定向码流

ISO/IEC14496-3:2009，subpart4 §4.6.8.2.3，印刷p168（整本PDF第644页），明确：
invert_intensity只在ms_mask_present==1且非AAC scalable时由ms_used翻相，否则为+1。
生产代码保持这个规则，没有为迎合FFmpeg修改mode2的符号。
https://xdksx.github.io/2022/04/09/live-flv/ISO14496-3-2009.pdf

新增48组合成raw_data_block：HCB14/15 × mode0/1/2 ×掩码选择 ×长窗/三种短窗分组。
从量化bin0的独立余弦IMDCT及正弦窗公式计算左右PCM期望，再走真实ADTS流式接口比较
整块/逐字节/随机切块和reset。参考计算不调用生产stereo/IMDCT函数。
此结果证明所列规则与路径；不冒称全量ISO认证或已排除后续标准勘误。

## 工具与分层

生成ROM、三类夹具、ISO选择下载、AAC/MP3数值测量与验证调度全部迁为Rust xtask。
保留官方清单哈希、成员校验、ZIP64 Range下载、RMS/peak/PNS门槛和固定对齐。
数学工具的f64仅用于开发参考，不进入整数生产解码。
Rust生成的两套ROM与原有生产表忽略注释、空白与可选尾逗号后逐token一致，三类夹具与原有二进制逐字节一致。

AIFC实现移至根目录qy-codec-aifc；COMM选择和前缀重放移至根目录qy-codecs-base。
Lite仅路由ALAC/AAC/MP3，再向基础层转发其余输入。旧构造保留兼容，推荐from_base。
基础独立测试保留全部AIFC用例并增加独立组装回归；Lite原有用例继续执行。

## 验收结果

- Rust1.97.0：`bash tools/verify_lite.sh`通过，覆盖主机测试、fmt、Clippy `-D warnings`、
  `thumbv7em-none-eabihf`的基础/插件构建与Clippy、Lite空feature及8种单feature、
  基础空feature及wav/flac/aiff单feature构建。基础依赖树不含插件或播放器。
- 主机合计117项：插件解码/组装78、Rust工具5、基础AIFC/组装21、X1 testkit/示例13。
  工具新增第5项在主验证之后单独复跑；完整日志及补充命令随交付包提供。
  原有测试全部保留，AAC的48组定向码流计为其中1个测试函数。
- Rust生成的ALAC/AAC/MP3夹具分别24/8/12个，与原二进制逐字节一致；两套ROM
  忽略注释、空白与可选尾逗号后逐token一致，生产数值未变。
- `cargo xtask verify-iso aac`的al00/01/02/18/19_44，以及`verify-iso mp3`的
  l3_10101/10206/20248/25204，9个选定官方向量全部通过。官方MD5清单的SHA256及
  每个成员MD5均校验；HTTPS、ZIP64和数值测量均由Rust工具完成。
  AAC与原报告最大绝对数值差约2.1e-14，RMS/peak/PNS门槛及固定对齐均保留。
- 原l3_10101参考少一个1152帧尾块，只比较原卡指定的同起点前缀；l3_10206原文件
  末尾含不完整物理帧，仍必须报Truncated并验证此前248832帧。没有把原向量错误藏掉。
- 增量fuzz：MP3 seed71运行14591次/61秒；Lite seed67运行30287次/61秒，均通过。
  `max_total_time=60`、`max_len=65536`、`timeout=10`，nightly-2026-10-17及cargo-fuzz0.13.2。
  地址检查开启；本环境仅关闭无法运行的LeakSanitizer，不把此结果称为泄漏检查通过。
  MP3种子含完整帧位预算损坏、物理截断、合法零裁剪信息及原夹具；合法零信息种子
  已单独验证输出1152帧、gapless未知。Lite同时包含基础、ALAC、AAC和MP3种子。

交付包包含相对main cc345f5的完整增量、相对上一交付源码的审阅差异及验证日志。
版权标准原文、ISO音频及派生PCM不随包分发。RF64/BW64、Full新格式、真实设备/MCU及
性能/实时性优化仍属后续工作；损坏有损音频保持明确报错停止，不自动跳帧。
