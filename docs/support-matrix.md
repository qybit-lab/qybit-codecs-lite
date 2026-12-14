# QyBit Lite 0.1.0 支持范围

## 格式

| 格式 | 支持 | 当前不支持 |
| --- | --- | --- |
| ALAC | M4A/MP4，16/20/24/32位，单/双声道 | 多声道ALAC及其他ALAC容器 |
| AAC-LC | M4A/MP4、MPEG-4 ADTS，1024帧，单/双声道，标记有损 | HE-AAC/SBR/PS、960帧、多声道、MPEG-2 ADTS与未实现的ADTS CRC |
| MP3 | MPEG-1/2 Layer III及MPEG-2.5，CBR/VBR，单/双声道，ID3、可信LAME裁剪，尾部APEv2/Lyrics3/ID3v1/零填充，标记有损 | Layer I/II、free-format、VBRI及未实现的emphasis |
| M4A容器 | 首box为ftyp，前置/尾置moov，stco/co64及32/64位box长度，单个受支持音轨 | fragmented MP4、外部媒体引用、多音轨选择及未实现的子编码 |
| 基础格式 | 复用固定QyBit版本的WAV（含RF64/BW64）、FLAC、AIFF/AIFF-C未压缩 | 基础实现不在插件内复制或另行维护 |

能识别MP4容器不代表支持所有MP4编码。完整物理帧中的非法位流与文件缺字节分别报告；
坏音频不自动跳帧。未知MP3延迟/填充不猜测裁剪，不删除真实前导静音。

## 系统与资源

- Windows x86_64：CLI和原生GUI；音频输出复用上游WASAPI独占后端。
- Linux x86_64：musl静态CLI和X11 GUI；图形环境仍需要X服务/XWayland及字体，音频使用ALSA hw设备。
- portable crates：纯Rust、no_std、无alloc/unsafe；thumb目标编译与虚拟嵌入式播放验证。
  其他架构可从源码构建，但没有对应二进制包不等于已在该架构实测。
- macOS及其他系统：解码库设计可移植；完整播放器尚无已验收的系统后端，不提供运行包。
- AAC/MP3工作区约180/61KiB，桌面全部格式与Probe各自工作区另计。Lite是格式范围，不是低RAM承诺。
- 尾置moov需要可定位存储；普通文件可用，不可定位源明确报错。前置索引的顺序媒体布局可顺序解码。
- 有损解码精度与无损逐样本一致分开报告；不重采样、不软件调音量、不静默回退共享输出。

Full尚未实现：HE-AAC v1/v2、WavPack整数无损、APE、Ogg Vorbis/Opus、DSF/DFF（DST另列）。

## 验证口径

v0.1.0正式源码发布：98项本地工作区测试通过，CLI通过28个独立参考音频核对，
覆盖ALAC/AAC的前置、尾置moov及MP3裁剪。PR #1 的Linux verify、Windows、fuzz
在push/pull_request下共六项CI通过；Windows CI完成CLI运行与参考核对，GUI完成构建与模型测试。
原生GUI窗口、真实声卡与MCU硬件均未实测，按用户要求留待后续单独验收。
正式交付为源码ZIP/tar.gz；二进制应用属于可选构建，见 [发布说明](releases/v0.1.0.md)。

构建、Wine兼容层运行、虚拟设备/时间与真实设备实测是不同层次。
各发行包的实际验证记录以交付报告为准；未将兼容层或模拟输出称为真实声卡/MCU验收。
