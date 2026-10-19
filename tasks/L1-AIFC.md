# L1：AIFF-C PCM 扩展插件

> 历史记录：本文件描述旧交付/cc345f5阶段。当前使用上游f472a07的F4/F5/E1，基础实现不再随插件分发，当前接口与结果见 [L6](../docs/l6-current.md)。

遵循根目录 AGENTS.md；本轮用户已批准开始 Lite 插件开发，替代先前“暂不做插件”的范围决定。
一次推进本卡，不修改被冻结接口。规范来源见 ../docs/specs.md。

## 支持与拒绝

- FORM/AIFC；COMM、FVER、SSND 的容器结构按 Apple AIFF-C 原文。
- 第一增量：twos 和 sowt 的 16 位补码，以及 fl32/fl64 的 32/64 位大端 IEEE 位模式。
  QuickTime 原文把 twos/sowt 定义为 16 位，其他整数宽度留待取得相应 AIFF-C 扩展依据后逐条加入。
- 单声道、双声道、三声道采用基础 AIFF 已核对的布局；其他布局拒绝，不猜测。
- 整数右对齐 i32，无浮点运算；float32 一个 i32，float64 两个 i32（低字在前），按位输出。
- 拒绝：基础 AIFF、NONE（由现有 codec 提供）、其他压缩类型、非整数或不受表示支持的采样率、
  SSND 在 COMM 前、未知 FVER、没有可靠布局的声道数。
- 结构错误为 Malformed，物理截断为 Truncated，尚不支持为 Unsupported，工作区不足为
  CapacityExceeded；记录独立明细。错误粘滞到 reset，错误后 pcm 为空。
- 有效样本帧数取 COMM；SSND offset 与帧后填充不作为音频。必须继续验证 FORM 内后续块，
  捕获重复必需块和尾部截断。FORM 后不属于本容器的数据不读取。

## 资源与接口

- 实现 Decoder + Resources，只依赖 qy-core；显式选择 AifcDecoder；LiteDecoder 在组装层按 COMM 选择；无需修改现有 qy-* 源码。
- 输入由调用者保留未消耗部分；连续窗口至少 278 字节，或一个 PCM 帧。
- 输出工作区由宿主提供 &'static mut [i32]；构造至少一个字，格式已知后检查至少一整帧。
  每批输出受工作区限制，不缓存整首文件、不嵌入大型数组。
- reset 不分配，release 按帧计算，partial release 保持剩余样本。
- 定位按已确认的 SSND 起点加目标帧字节数；清空待取样本，只发布目标帧之后的数据。
- 资源不足必须区分于数据截断；缩小工作区不会改变可解码文件的样本值。

## 夹具与独立参考

- Rust 手工构造容器、独立写出期望字，不调用被测转换函数生成期望。
- 极值、正负零、次正规数、NaN payload、无穷、浮点64高低字、1/2/3声道、完整与部分 release。
- chunk 奇偶、Pascal 字符串奇偶、未知大块、SSND offset、SSND 尾部多余数据、FVER/COMM 排列。
- 检查无效长度、重复或缺失必需块、压缩类型/宽度矛盾、截断、资源不足、错误后 reset。
- 一次性、每次1字节、随机切块（固定种子1..32）样本、格式及最终错误一致；损坏输入已发布的
  完整帧前缀也必须一致，不能以不同错误发现时机掩盖漏帧或重复帧。
- 用 FFmpeg 生成并独立解码可支持的夹具作第二参考，只在测试进程运行，不进生产依赖。

## X1 改写增量（基线 d323924）

- 采用仓库的 `qy-testkit::check/check_seek`，只作 dev-dependency；覆盖全部支持类型与声道、
  截断/坏头/零帧/reset，以及 FFmpeg 读写的全部可用测试源；逐字比较独立参考。
- 原有格式专项、部分 release、背压、错误明细、随机/突变、真实 Core 测试全部保留。
- LiteDecoder 转发 Decoder 的全部方法及 Resources；组合 AIFC 扩展与 AutoDecoder（含基础 NONE）。
  路由头部缓冲由宿主提供，至少12字节，最大需求为 FORM 到首个 COMM 结束的原始字节数。
  超限给明确的容量原因，不使用失败后回退。测试给4096与32768字节，并验证32字节不足。
- 独立 std 桌面新类型实现 Diagnostics，并经 HostResources::with_decoder 实际播放混排；
  校验真实 Engine、pack、队列与渲染循环的输出、流复用、错误报告。假设备不接受浮点，浮点仍由
  Decoder/Core 的按位参考测试验证，不声称已验证真实声卡接受浮点。
- 可移植包 no_std 编译；桌面适配不做 thumb 构建。Player 的虚拟时间组装另行测试；真实 MCU 与板级时序尚未验收。
- 新增 lite_decode libFuzzer 目标，对路由和选中解码器的分块输出、格式、错误与明细作比较。
- 本轮不实现 ALAC/AAC/MP3，不创建 Full 空包，不改现有 CLI/GUI 的组装。

## 验收

1. 主机测试、无默认 feature 构建、Clippy -D warnings、fmt 全部通过。
2. thumbv7em-none-eabihf 的 build 与 Clippy 通过，只代表可编译。
3. 契约：NeedInput/NeedOutput/End 分明；eof 后不返回 NeedInput；背压不消费输入；错误粘滞；
   reset 复用缓冲；定位结果与顺序解码切片相同。
4. 有界损坏输入随机测试与每字节突变回归；libFuzzer 的 600 秒运行单独记录，不以随机回归冒充。
5. 记录 struct 大小与工作区公式；尚未实测的吞吐、栈、MCU 和真实设备明确标为未运行。

## 范围外

ALAC、AAC、MP3 的代码与详细任务卡；Full 包实现；播放器/自动选择器/硬件输出修改。
