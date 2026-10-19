# L7：Lite 应用组装与解析跳转接入

状态：已完成软件验收；用户授权插件仓库与主仓库 B 并行推进（2026-10-19）。
当前插件基线为 7905382，已核对的上游 main 为 02228fddb9c0484e127ab798ee8689a1fb2763f3。
本卡不修改主仓库，不提前假定 B 的方法名、错误类型或发布 tag。

## 分工与依赖

主仓库提供通用解析跳转契约、核心调度、各读取入口与 testkit 支持、尾部索引示例和正式版本。
插件提供 M4A 解析策略、LiteFormats、文件信息、CLI/GUI 薄入口及真实格式集成测试。
所有生产解码器继续纯 Rust、no_std、无 alloc/unsafe；桌面应用组装使用 std。

## A：可独立推进的应用组装

1. 桌面适配提供统一的解码器构造函数，复用现有 assemble 示例的工作区配置；
   播放与 Probe 各自创建一次资源，换曲 reset 后复用，不在每次 probe 时泄漏新工作区。
2. 实现公开 Formats 的 LiteFormats：resources、decoder、prober、extensions、names。
   覆盖官方基础格式和已支持的 ALAC/M4A、AAC-LC/ADTS、MP3；声明扩展名不等于支持容器中所有子类型。
   AAC/MP3 必须保留结构化有损标记，时长未知就返回 None，不猜测。
3. 插件仓库提供 CLI/GUI 薄启动入口，调用 qybit::run / qybit_gui::run；GUI 可选 feature。
   不复制 CLI、界面、播放调度或设备后端，不将生产依赖指向示例 crate。
4. Probe 复用正式解码解析及公开读取辅助接口。先测试前置 moov M4A，尾置 moov 按 B 集成后验收。
5. 增加扩展名/格式名、真实文件 Probe、CLI help/decode、GUI 模型集成测试。
   CLI decode 的 PCM 与独立参考比较，不能只断言退出码。

## B：需要等待上游契约确定的接入

收到上游公开方法签名与语义、失败分类、示例用法及 testkit 用法后再实施；
不自行模拟或向现有 seek_request 塞入解析跳转，不修改用户定位语义。

1. M4A 沿顶层 box 长度寻找 moov，在资源允许的范围内保存并验证索引，再请求音频包位置。
   moov 前置和尾置均走同一解析/解码路径，不修改音频包、不重写原文件。
2. 使用 B 的解析跳转请求；只决定需要的绝对文件位置，不执行 I/O。
   reset 清除请求、EOF/容器状态、索引及输出状态，工作区保持复用。
3. Lite 路由和 DesktopDecoder 正确转发新的请求方法；E3 容器认领与子类型支持分开，
   container=true 时可将大头部转交容器解码器，不等待整个索引进入路由窗口。
4. 音源不可定位时，前置索引且可顺序读取的源仍按既定支持范围处理；
   必需跳转失败由上游协议报告，不反复重开，不用 FastStartSource 隐藏失败。
5. FastStartSource 暂留作兼容与独立对照，不作为新正式路径的必要依赖。

## 最终验收与发布

- 在主仓库正式版本发布后，将同一来源的所有基础 crate 切换到同一个 git tag，
  包括契约测试；更新 Cargo.lock 和 CI。tag 未发布前只记录实际验证的提交，不猜测 tag 内容。
- 按新 testkit 检查整块、逐字节、随机分块及 reset 复用；识别与含解析跳转的完整解码一致。
- 用真实 ALAC 与 AAC 的前置/尾置 moov 文件，经 CLI decode、Probe、真实 Core、桌面及嵌入式
  仿真比较参考 PCM；覆盖定位、暂停换曲、短读、非法索引、截断、跳转失败和跳转后 EOF。
- 保留原 MP3 修复、AAC 48 组定向回归和 ISO 数值门槛；基础格式仍由上游维护。
- Rust fmt、Clippy -D warnings、适用目标测试、no_std/thumb 及 feature 组合检查；
  新容器跳转路径执行 120 秒增量 fuzz（seed=83，max_len=65536，timeout=10），
  输入包含原始前置/尾置 ALAC/AAC 文件、截断与错误偏移；检查整块/随机分块一致和新识别契约，
  无 panic、地址错误或跳转协议违约。失败输入必须保留为回归，门槛不得放宽。
- 真实声卡、MCU 实时性与资源实测单独报告；主机/仿真结果不得标为硬件验收。

## 当前记录

已核对现有 Formats 接口、示例应用组装和插件 assemble/diagnostics 实现。
主仓库 B 已在 v0.1.0 发布，本卡应用组装、原生解析跳转及软件验收已完成。
结果与限制见 docs/l7-application.md，原始日志随交付包提供。
