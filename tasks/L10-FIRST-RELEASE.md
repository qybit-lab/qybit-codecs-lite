# L10：Lite 首个正式源码版本

日期：2026-10-24。范围：v0.1.0 源码发布，暂不做真实声卡、GUI 窗口及 MCU 实物测试。

## 发布条件

- PR #1 的代码基线 fd2ee7db0e7f3012bb324aa6bf09d398d06d4fa5 的六项 CI 全通过；
  本轮只增加发布文档、固定 tag 接入示例和已声明的许可证正文，不改运行时代码或锁文件。
- 补齐 CHANGELOG、许可证文本、发布说明与最新验证口径；生产源码、测试夹具与验证工具一并保留。
- 审核并合并 PR，正式 tag v0.1.0 指向 main 中含发布文档的提交；不覆盖已有 tag。
- 创建非 prerelease 的 GitHub Release；自动源码 ZIP/tar.gz 为正式交付，CLI/GUI 为可选源码示例。
- 不发布 crates.io，不改变仓库可见性，不将未实测硬件写为已验收。
- 核对 tag、目标提交、版本号、依赖来源、源码资产与发布页面。

验证记录：98 项本地测试、28 项 CLI 独立参考核对、Linux/Windows/fuzz 六项远端 CI。
具体格式、MCU J/k 及未运行项见 docs/support-matrix.md、docs/l9-m4a-migration.md。
