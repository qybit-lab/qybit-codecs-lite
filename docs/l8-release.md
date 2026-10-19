# L8：Lite 0.1.0 发行记录

日期：2026-10-19。范围为Lite的软件发行收尾，不增加Full格式，不修改主仓库。
从已交付的插件提交 `1cede661fb4adae71400f7f4020397f16c520da9` 的校验归档恢复，
继续固定上游 `v0.1.0`（`5e9a9fc075d1db84991913cd94bfc20604d18941`）。
本次未改动生产解码算法、M4A解析协议或播放器路径。

## 本次完成

- 插件工作区版本统一为0.1.0，保留锁定依赖、no_std解码库、LiteFormats、CLI/GUI薄入口。
- 实际生成Windows x86_64 GNU的CLI与GUI EXE，以及Linux x86_64 musl静态CLI与GUI。
- Rust xtask增加 `package`、`verify-package` 与 `smoke`；不依赖Python完成构建、打包和发行核对。
- ZIP带中文使用说明、支持边界、manifest和SHA256SUMS。检查平台、架构、Windows子系统、
  Linux静态属性及全部文件哈希；缺少程序、选错平台或内容被改动时拒绝。
- 独立仓库CI添加Linux打包和Windows原生MSVC打包、实际CLI核对与构建产物上传。
  只配置工作流；没有推送远端、触发远端CI或发布GitHub Release。

## 本地验证

| 项目 | 结果 |
| --- | --- |
| `tools/verify_lite.sh` | 通过：fmt、Clippy（拒绝警告）、97项测试、组装示例、thumb及feature组合、桌面GUI编译 |
| Windows实际链接 | CLI与GUI均通过；PE为x86_64，分别为console/GUI子系统 |
| Windows导入项 | 仅检查到Windows系统DLL；无额外GCC运行库DLL依赖 |
| Linux发行程序 | ELF x86_64；无PT_INTERP、无DT_NEEDED；CLI解压后可运行 |
| 实际Linux CLI | 28个独立参考样本通过；损坏M4A返回失败 |
| 打包复核 | Windows/Linux ZIP全部文件、manifest和SHA256SUMS一致；负向检查拒绝缺失GUI、错误平台及篡改文件 |

28个样本包括：ALAC 16/24位、单/双声道、44.1/192kHz、moov前/后（16个）；
AAC-LC单/双声道的ADTS与moov前/后M4A（6个）；MP3 MPEG-1/2/2.5与LAME裁剪（6个）。
ALAC逐样本精确一致；AAC/MP3保持既有每声道RMS `< 2^-15 / sqrt(12)`、peak `<= 2^-14`
的归一化门槛，并核对声道、采样率、输出位深、长度与有损标记。
核对程序读取已保存的独立参考PCM，不在运行时调用FFmpeg生成答案。

本次未重新执行长时间fuzz或ISO原向量测试，因为没有修改生产解码路径；原L7记录仍作为历史依据，
不把旧结果计作本次重跑。CI保留各fuzz目标。

## 尚未完成的环境验收

- Windows运行：本环境Wine的wineserver创建套接字返回 `Operation not permitted`，无法启动EXE。
  已构建不代表已在Windows实机运行；需要Windows原生CI或用户机器验证。
- 原生GUI窗口：本环境Xvfb同样因套接字限制不能启动；已完成GUI编译及界面模型测试，未验证真实窗口。
- WASAPI独占、ALSA真实声卡、硬件bit-perfect、真实MCU实时性和资源余量均未实测。
- macOS和其他系统未提供已验收播放器后端与发行包。便携解码库不局限于Windows。

Lite当前支持范围与明确限制见 [support-matrix.md](support-matrix.md)。Full仍是后续工作。

## 复现

安装Rust 1.97.0、clippy/rustfmt与目标平台工具链，执行 `bash tools/verify_lite.sh`。
Linux发行：

```sh
rustup target add x86_64-unknown-linux-musl
cargo build --locked --release -p qybit-lite --features gui --bins --target x86_64-unknown-linux-musl
cargo xtask smoke target/x86_64-unknown-linux-musl/release/qybit-lite --output dist/smoke
cargo xtask package x86_64-unknown-linux-musl
cargo xtask verify-package dist/qybit-lite-0.1.0-linux-x86_64.zip
```

Windows原生MSVC：

```powershell
cargo build --locked --release -p qybit-lite --features gui --bins
cargo xtask smoke target/release/qybit-lite.exe --output dist/smoke
cargo xtask package x86_64-pc-windows-msvc --bin-dir target/release
cargo xtask verify-package dist/qybit-lite-0.1.0-windows-x86_64.zip
```

分发ZIP的manifest记录实际构建目标（本地Windows交付为GNU，CI使用MSVC），不能混称。
源码归档附本次变更patch和验证记录；原始标准文档及未获再分发许可的ISO向量不随包附带。
