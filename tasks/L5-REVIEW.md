# L5：独立审查修复与基础/Lite 边界

> 历史记录：本文件描述旧交付/cc345f5阶段。当前使用上游f472a07的F4/F5/E1，基础实现不再随插件分发，当前接口与结果见 [L6](../docs/l6-current.md)。

基线 main `cc345f5dca2901cf848a96b5d7836bb93f95ca3b`；输入为已交付 d859328 插件。
用户2026-10-19授权本轮修复、Rust 工具迁移与基础/Lite拆分；不改冻结 X1 或设备代码。

## 顺序与支持范围

1. MP3：Lavc/Lavf 非 LAME 编码的 delay=padding=0 表示无可信裁剪信息；保留音频，
   不猜测裁剪。继续校验 MPEG/Tag CRC、帧数/字节数；真实音频损坏仍停止。
   完整物理帧内部位流不足/越界是 Malformed；实际文件缺字节才是 Truncated。
   针对 libshine、保留 LAME 真实首尾裁剪与真实前导静音写参考及分块回归。
2. AAC：按 ISO14496-3:2009 §4.6.8.2.3 的 invert_intensity，mode1 按 mask翻相，
   mode0/2 不额外翻相。两种IS码本、所有mask模式、长/短窗和分组，独立谱/PCM回归。
   不为迎合参考实现而改弱标准；FFmpeg差异明确记录，不宣称全量认证。
3. Python 工具迁移到 Rust xtask：生成夹具与ROM、下载原向量、数值验证均迁移，
   检查原文哈希、全部码字/分块、参考门槛不得删减。工具可用std，生产仍no_std无alloc。
4. AIFF-C四种PCM扩展归基础维护，Lite仅ALAC/AAC-LC/MP3；组合层依赖基础实现。
   不复制两份AIFF-C代码；基础独立构建无需插件。RF64/BW64及Full新格式另卡待开发。

## 验收

- 每步先测试再推进；MP3完整帧损坏/真实截断稳定分类、零元数据不拒绝整曲。
- AAC独立数学期望与合成raw_data_block；mask 0/1/2 × HCB14/15，不能只比较两实现。
- Rust1.97 fmt、Clippy-Dwarnings、主机测试；基础/插件thumb build/Clippy及单feature组合。
- 保留原测试，FFmpeg仅独立测试参考；ROM迁移校验语义和哈希，原文不分发。
- 最终解码器与组合层各60秒增量fuzz，记录种子/次数；硬件和实时性不在本卡验收中。
- 交付当前main可应用增量、支持边界和验证记录；无远端写权限时给可审查补丁，不绕过权限。

## 完成记录

四项代码工作及本卡验证已完成，结果与限制见 [L5审查记录](../docs/l5-review.md)。
主机117项、Rust1.97 Clippy、thumb及feature组合通过；选定9个ISO向量通过；
MP3/Lite各60秒增量fuzz通过。标准原文及ISO音频仅作本地验证输入，不随源码交付。
