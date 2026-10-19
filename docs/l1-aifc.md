# L1 AIFF-C：X1 改写与验收

日期：2026-10-17。基线 `d32392448159c5b7a076db9fd35209d1ec55d2ef`。
任务：[L1-AIFC](../tasks/L1-AIFC.md)；依据：[specs](specs.md)；接入：[X1](x1-integration.md)。

## 实际交付

- AifcDecoder：twos/sowt 16位、fl32/fl64 32/64位，1/2/3声道；原解码算法保持。
- LiteDecoder：与已有 AutoDecoder 在组装层静态组合；COMM 之前保留原始头部，NONE 仍用原实现。
- DesktopDecoder：单独 std 适配，Diagnostics + HostResources::with_decoder；有可运行启动示例。
- qy-testkit 只作 dev-dependency；原专项/独立参考/背压/错误明细/随机回归全部保留。
- 现有 qy-* 源码、核心状态机、CLI/GUI 没有修改；只新增 plugins 与独立 CI 工作流。
- ALAC、AAC、MP3、Full 尚未实现，没有创建对应空壳或声称完整 Lite 已完成。

## 保真与资源

整数为右对齐 i32；float32 为原始32位，float64 为两个 i32（低字在前），不做浮点运算。
正负零、次正规数、NaN payload（含 signaling NaN）和无穷位模式均保持。
PCM 必须容纳一整帧；RAM 为提供的字数×4。输入连续窗口至少278字节；直接解码器能流式跳过大元数据。

组合层另外需要宿主指定容量的头部切片（测试4096/32768字节）与独立 AIFF-C PCM 工作区，
超限报告 PrefixWorkspace 的所需/现有容量；具体公式与局限见 X1 接入文档。
默认开启 aifc/wav/flac/aiff；已有格式各有 feature，关闭后不链接其生产实现。
仅开启 aifc 时的生产依赖树只有本项目的 AIFF-C、AutoDecoder 空基座、Core 与 PCM 表示库。
直接依赖 AifcDecoder 可进一步省去组合层。桌面适配使用 std，不冒充可移植解码器。

## 检查

Rust1.88.0：fmt、主机 Clippy -D warnings、全部25项测试、启动组装示例。
thumbv7em-none-eabihf：两个可移植包 build/Clippy、无 feature 构建、仅 aifc 构建/Clippy。
另外运行上游 qy-testkit 与 qy-ext-demo 的测试，确认契约工具及示例场景通过。

- 12种类型/声道组合与独立参考逐字比较；整块、逐字节、32种随机切块及部分 release；一帧工作区。
- 所有截断点、坏字段、零帧、错误后 reset、双向/越界定位；10,000随机输入与逐字节突变。
- FFmpeg6.1.1-3ubuntu5 只作为测试工具：解码12种手工源，反向写出9种可支持源；全部逐字一致，
  同时接入 qy-testkit。twos 反向写入未测，因为该工具通常写基础 AIFF。
- 直接/组合解码器经真实 Core 验证短读、部分输出、定位失败降级、停止后旧代次拒绝。
- 桌面假设备：扩展/NONE/WAV/FLAC 经真实 Engine、pack、队列、渲染循环混排，逐字节一致、
  同格式共用设备流、零欠载，错误及资源明细进入报告。
- 嵌入式虚拟时间：真实 Player、静态队列、Feeder，混排、暂停恢复、坏曲跳过、直接定位及顺序降级，
  逐字节一致、零欠载。模拟时序不是板级实测。
- 新增截断 ID3 回归锁定错误后的诊断计数；保留加强的 fuzz 断言。触发原因见 X1 接入文档。

## fuzz

libfuzzer-sys0.4.10、cargo-fuzz0.13.2、nightly2026-10-17，AddressSanitizer 开启。
以12种支持夹具为种子；首字节控制分块种子，比较完整样本（包括错误前前缀）、格式、结束/错误与明细。
新增 lite_decode 同时比较路由选择、底层 WAV/AIFF 明细及 ID3 跳过计数。

本环境的 LeakSanitizer 不能读取 /proc 下的线程状态，所以本轮设置 ASAN_OPTIONS=detect_leaks=0，
只关闭泄漏扫描，地址检查仍启用。工作区在宿主初始化时一次性取得，生产解码器无分配。
具体命令、时长、次数与退出码以交付包 validation/summary.json 和原始日志为准。
CI 对两个目标各跑60秒回归；本轮直接 AIFF-C 的600秒验收另列，不把60秒说成600秒。

## 未运行

真实声卡、真实 MCU、板级读取/解码时间、栈高水位、最终固件 RAM 与数字回环。
浮点没有在真实输出设备上验收。当前组合层不启用带 ID3 前缀的 AIFC 扩展，也不支持 SSND 在 COMM 前。
这些不影响已列出的支持范围，但不能据此宣称真实设备 bit-perfect 或完整 Lite 已完成。
