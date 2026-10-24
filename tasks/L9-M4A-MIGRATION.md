# L9：M4A 接入复核与主仓库地址迁移

状态：本地软件验收通过（2026-10-24）。基线为插件仓库 main 的 93b7819。
结果和未运行项目见 [验收记录](../docs/l9-m4a-migration.md)。

## 范围

- 根工作区及独立 fuzz 工作区统一依赖 `https://github.com/qybit-lab/qybit` 的
  `v0.1.0`；分别运行 `cargo update`，提交两个锁文件。
- 核对 tag 指向 5e9a9fc075d1db84991913cd94bfc20604d18941；不混用旧地址的同名类型。
- 保留已有原生 `take_jump`、容器认领、LiteFormats、CLI/GUI 薄入口及工作区设计。
- 更新发行工具中的源校验，否则新地址的锁文件不能生成发行清单。
- MCU 声明：前置索引 J=0；尾置索引 J=索引前 mdat 数+1；数据阶段 k=0。
  该声明适用于当前支持的单音轨、顺序媒体布局，板级另测 jump_us 及读取/解码时间。

## 验收

1. qy-testkit 对真实 ALAC/AAC 前置、尾置 M4A 运行契约、识别及 reset/分块检查。
2. 增加多个 mdat 的跳转计数回归：整块、逐字节、随机分块，J 与上述声明一致，
   首次 PCM 后无解析跳转；PCM 与已有独立参考逐样本一致。
3. 运行全工作区测试、fmt、Clippy、thumbv7em-none-eabihf 构建/特性检查、CLI/GUI 构建。
4. CLI smoke 核对 28 个既有真实音频文件，使用 ALAC 精确比较和 AAC/MP3 原有误差标准。
5. 记录未运行的硬件检查；如发现上游缺口，兼容补充归入 0.1.1，破坏性修改归入 0.2.0，
   不在插件内复制或改写核心来绕过接口。

来源：主仓库 v0.1.0 的 AGENTS.md、docs/x1-extensions.md、docs/e6-jumps.md。
