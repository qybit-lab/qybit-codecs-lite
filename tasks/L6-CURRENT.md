# L6：对齐更新后的基础格式与E1

基线 QyBit main f472a07e1825b5cc905a96ef640523715114e2f1。
发现上游已完成F4/F5/E1/E2，先前cc345f5的基础迁移方案改为直接依赖官方实现。
本插件作为独立Git仓库检出到QyBit的plugins目录，不进入主仓库workspace，不修改Core/设备/应用。

## 实施与验收

1. Lite只保留ALAC/AAC/MP3路由，基础一律交官方AutoDecoder；移除AIFC实现与COMM前缀副本。
   推荐构造LiteDecoder::new(auto)，不再取得独立AIFC PCM和路由prefix。
   基础格式随上游F4/F5，包括RF64/BW64、twos/sowt1–32位、大小写浮点类型。
2. AAC Config::format、MP3 Header::format返回E1结构化lossy格式；ALAC和基础保留无损。
   Desktop转发source_notes；不改变PCM或精度，不新建CLI/GUI，不改冻结Decoder/Resources。
3. 保留原MP3/AAC定向回归、参考门槛、分块、Core/桌面/嵌入式仿真用例。
   原prefix容量测试改为验证无需prefix即可流式处理大头部；原sowt24拒绝例改为正式支持，
   损坏浮点位数仍按F5严格拒绝。旧独立AIFC测试由上游qy-codec-aiff全量测试承接。
4. Rust1.97 fmt/Clippy-Dwarnings、主机全测、thumb和feature组合；当前基线的AIFF/WAV/testkit/扩展示例回归。
   9个选定官方向量与迁移工具结果不变；最终MP3/Lite各60秒fuzz记录次数和种子。
   软件、仿真与硬件结果分开；Full与E2应用组装不在本卡开发范围。

规范与工作区仍沿用L2/L3/L4/L5；本卡只删除冗余基础缓冲、增加来源标记，不引入新解码算法。
