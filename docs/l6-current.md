# L6：复用当前基础层与结构化有损标记

> 当前尾置索引和应用接入已改为 v0.1.0 的 take_jump，见 [L7](l7-application.md)；下文保留原阶段记录。

基线为QyBit f472a07e1825b5cc905a96ef640523715114e2f1。上游在L5验证期间完成F4/F5/E1/E2，
因此交付采用直接复用官方AutoDecoder的方案；不交付先前试作的qy-codec-aifc/qy-codecs-base。
QyBit的Core、官方解码器、设备与应用源码没有改动。本仓库独立检出到QyBit/plugins。

## 边界与迁移

- 基础WAV/FLAC/AIFF（含RF64/BW64及F5全部AIFF-C类型）只由上游维护。
  Lite只分派ALAC/M4A、AAC-LC/M4A/ADTS、MP3；其余交官方AutoDecoder，不在失败后换用其他解码器。
- 构造从旧的`new(aifc, auto, prefix)?`改为`new(auto)`；不再取得第二个基础PCM缓冲或COMM缓存。
  这是尚未发布的插件组装API调整，冻结Decoder/Resources契约不变。
- 基础AIFC独立解码测试由上游qy-codec-aiff的完整测试承接；原插件的混排、Core、桌面、嵌入式
  仿真与分块/定位测试保留。独立夹具生成函数仅留在tests/support，生产中没有AIFC解析副本。
- 原prefix容量拒绝用例改为证明不需要额外缓存即可流式处理大元数据；原sowt24拒绝例随F5改为支持，
  用不合法fl32/sampleSize24继续检查严格拒绝及上游错误明细。未放宽损坏音频处理或误差门槛。
- 新增13种上游F4/F5夹具经Lite的回归，读取独立生成的.expect逐字比较PCM词，包含RF64、BW64、
  twos1/24/32位、sowt8/20/24/32位及大小写fl32/fl64，整块/逐字节/随机切块一致。
- AAC Config::format与MP3 Header::format返回结构化lossy格式；ALAC和基础保持无损。
  原真实X1桌面混排测试检查6首AAC和3首MP3的lossy_tracks索引，ALAC不误标；设备流复用与字节比对保留。
  DesktopDecoder转发官方source_notes。没有新增CLI/GUI，E2应用组装由调用方选择。

L5的MP3零裁剪信息兼容、完整帧错误分类、AAC按ISO14496-3:2009的48组相位回归、Rust工具迁移均保留。
AAC没有为匹配FFmpeg而修改mode2相位；依据与边界见L5的规范记录。

## 验证

Rust 1.97.0 的 `bash tools/verify_lite.sh` 完整通过：fmt、Clippy（拒绝警告）、
插件主机测试、上游 WAV/AIFF/AutoDecoder/X1 回归、thumb 构建及 Clippy、空特性和各单特性构建。
最终完整日志为交付包 `validation/final-verify.log`；早期失败日志不作为最终验收结果。

Rust ISO 检查器在本基线复核 AAC al00/01/02/18/19_44、MP3 l3_10101/10206/20248/25204，
9 个选定向量均通过，沿用 L5 的固定对齐与数值门槛。不是全量 ISO 认证。
本基线增量 fuzz：MP3 10,926 次/61 秒，Lite 35,674 次/61 秒；无断言或地址错误。
ROM 与夹具生成的迁移一致性记录保留在 L5，生产数值未因基线适配而更改。
软件测试不代表真实DAC或MCU实时性验证；Full新格式仍为规划。
