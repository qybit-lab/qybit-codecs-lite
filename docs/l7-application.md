# L7：v0.1.0 应用接入

本页保留L7时的记录。Windows实际链接和独立发行包已在 [L8](l8-release.md) 补齐，以L8为最新验证状态。

主仓库固定 tag v0.1.0（5e9a9fc），插件不修改主仓库。任务与验收范围见 tasks/L7-APPLICATION.md。

## 实现

- 根 Cargo 工作区与独立 fuzz 工作区的所有基础 crate 均使用同一 Git tag。Cargo.lock 固定实际提交。
- Mp4Decoder 记录首个索引之前的媒体 box 位置，遇到 mdat 时请求跳到该 box 之后，读 moov 后请求回到
  原媒体 box。32/64位长度和溢出检查保留；再次经过同一 moov 时只跳过已验证索引，不重置音频状态。
  无长度的 mdat 延伸至EOF，不能再跟尾置moov，仍明确拒绝。多份不同 moov 仍视为损坏。
- 生产位置均为原文件字节位置；不做 faststart 重定位。Lite 的 ID3 前缀偏移叠加到解析跳转及用户定位。
  reset 清空请求与索引状态，复用宿主切片；DesktopDecoder 转发 take_jump/预滚。
- Mp4Decoder::identify 无分配、不复制 moov，复用 Track 与编码配置解析。认出 ftyp 即可 container=true；
  只有索引及首包前的 box 结构都已检查才给 Supported。它不验证音频包熵码，损坏包由完整解码处理。
- LiteFormats 在播放/读取线程分别创建一次资源，Probe 复用自己的解码器与窗口，不按每个文件重新泄漏资源。
  M4A 时长来自验证后的编辑列表；ADTS和无可靠总长度的MP3返回未知时长，不猜测。
- 插件提供 qybit-lite 与可选gui的 qybit-lite-gui，只调用上游应用库。目录、文件筛选、报告、设备策略均复用。
- 基础回归夹具从固定tag快照而来，保留独立 .expect 与参考 PCM，SOURCE.json记录来源及SHA256；
  不复制基础解码器。无需把本项目放在主仓库的plugins目录才能构建或测试。

## MCU 跳转预算

顺序媒体布局的数据阶段 k=0；尾置moov的文件头阶段 J 为索引之前需要越过的 mdat 数量加回跳1次。
通常一个 mdat 的文件为 J=2，不能把它当作所有 M4A 的固定上界。
板级按目标文件范围配置 J 和实测 jump_us；预算不足应据上游规则报告，不能宣称硬件实时性已验证。
嵌入式测试只使用声明的虚拟耗时，不是MCU测量。

## 本轮回归

- 原始前置/尾置ALAC/AAC文件，不经FastStartSource，经qy-testkit、真实Core桌面路径与嵌入式虚拟宿主。
- CLI decode和Probe读取前置/尾置及ID3前缀尾置M4A；ALAC逐样本一致，AAC保留原RMS/peak门槛。
- GUI模型使用原始尾置M4A读取信息并经真实播放路径向假设备输出独立参考字节。
- 不可定位源跳过尾置文件后仍能播放前置文件，解析失败不反复打开。
- 新识别fuzz发现的零长度未知box、非ftyp首box及首包前坏box已保留输入和回归。

## 最终验收

- Rust 1.97.0 的独立插件工作区 94 项测试全部通过，包含原有解码/参考测试、48组合成AAC相位回归、
  新识别与尾置索引回归、应用入口和嵌入式测试。此前146项含主仓库测试，统计范围不同；本次没有删除插件旧测试。
- `tools/verify_lite.sh` 完整通过：fmt、Clippy -D warnings、主机测试、assemble、thumb构建及Clippy、
  空特性和8种单特性、GUI Clippy及CLI/GUI二进制构建。
- Windows GNU目标的CLI/GUI及测试代码通过Clippy交叉检查；未链接Windows exe或运行Windows实机。
- Linux x86_64 CLI/GUI musl静态release构建成功，readelf确认无动态依赖与解释器；
  静态CLI的尾置ALAC解码与参考字节完全一致。本机GNU目标也完成构建；release CLI解出原始尾置ALAC文件4607帧，另有参考PCM逐字节核对。
  GUI只运行模型/假设备集成，不宣称已做图形窗口截图或真实声卡验证。
- 新M4A识别fuzz：seed83、237196次/121秒；Lite组合fuzz：seed83、151485次/121秒（最终复跑；此前另有128399次通过）。
  max_len=65536、timeout=10，使用nightly-2026-10-17/cargo-fuzz0.13.2与地址检查。
  detect_leaks=0，不能作为泄漏检查通过的证据。发现的四类识别问题全部保留原输入与专项回归。
- 所有基础crate的Git源均为v0.1.0同一提交，主仓库源码未修改。当前没有发现阻塞接口；CLI帮助程序名的非阻塞0.1.x建议见 [主仓库补充建议](upstream-requests.md)，没有0.2.0需求。

硬件数字输出、MCU实时性及资源实测仍未运行；Full新格式不在本轮范围内。
