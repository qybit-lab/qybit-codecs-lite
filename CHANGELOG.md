# 更新记录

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
