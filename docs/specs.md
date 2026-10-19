# 规范出处

实现前核对原文。版权原文不入库；来源、版本、章节与本地 SHA-256 校验记录于此。

| 资料 | 用途与边界 | 来源 |
| --- | --- | --- |
| Apple AIFF-C，正文1991-08-26，PDF标题9/26/91 | Common Chunk、Format Version Chunk、Sound Data Chunk、Pascal string；原文不定义 sowt/twos/fl32/fl64 | https://www.mmsp.ece.mcgill.ca/Documents/AudioFormats/AIFF/Docs/AIFF-C.9.26.91.pdf ，与根目录 docs/specs.md 的 Apple 原文记录交叉核对 |
| Apple QuickTime File Format，Sound sample descriptions | twos=16位大端补码，sowt=16位小端补码，fl32/fl64=浮点。它定义 QuickTime 类型码，不把这些说成1991年AIFF-C原文定义 | https://developer.apple.com/documentation/quicktime-file-format/sound_sample_descriptions |
| Apple QuickTime 4 Reference，July 1999，Chapter 20，p.666 | Constants for Additional Audio Compression Formats 明确 float32/float64 是 big endian IEEE；代码按位重排，遵循既有 qybit 浮点字约定 | https://www.mmsp.ece.mcgill.ca/Documents/AudioFormats/AIFF/Docs/QT4Reference-extract.pdf ，Apple 原文摘录，共9页 |

## 2026-10-17 实际取得与核对

- AIFF-C：45页，SHA-256 `04417236851b4e5a9c792d144ed6aa73e9154553c60369de3d9919dcf20845bd`，
  与 qybit 原记录完全相同。核对 §2 数据类型、chunk 边界和零填充；§3 FVER；§4 COMM 与
  Pascal string；§5 SSND、offset、帧数和布局；前言 Number of Sample Frames 明确以 COMM 为准。
- QuickTime Sound sample descriptions：从官方 Markdown 入口取得，SHA-256
  `e3ec54c425ec02721a4995eb3fa7b44717f69d6c576398400e647897bf8d5f24`。
  入口：https://developer.apple.com/tutorials/data/documentation/quicktime-file-format/sound_sample_descriptions.md 。
- QuickTime 4 Reference 摘录：SHA-256
  `d5b94844883f1f21a8560c7a9bf2097e88a8889c45333b8a71164f1ce576cabe`，核对 p.666 的浮点字节序。
- 类型码来自后续 QuickTime 定义，以 AIFF-C 的 compressionType 扩展机制承载，是本插件明确采用的
  扩展策略，不声称1991原文定义了这些类型。独立 FFmpeg 6.1.1 读写的 AIFC 文件用于互操作参考。
- 只实现官方明示的16位 twos/sowt。其他工具接受24/32位不等于已取得 Apple 对该扩展的定义，
  不依据参考解码器“能播”就扩大支持范围。大写 FL32/FL64 同样留待单独定义后加入。

版权原文放在 `docs/specs/local`（git 忽略），不随代码发布。

## L2：ALAC/M4A

- Apple 官方 ALAC 仓库：<https://github.com/macosforge/alac>，固定提交
  `c38887c5c5e64a4b31108733bd79ca9b2496d987`。在 Apache-2.0 许可下保存
  `ALACMagicCookieDescription.txt` 与 LICENSE 于 `specs/alac/`；文档 SHA-256
  `5a554ec6b2eb515d7ec23080584dcc11515a321630c0bd7c804c6eb4ad89397e`。
  原文说明24字节配置、帧长、位深、Rice 参数、声道、采样率与可选 chan；算法核对
  `codec/ALACDecoder.cpp`、`ag_dec.c`、`dp_dec.c`、`matrix_dec.c`，不链接这些 C/C++ 文件。
- ISO/IEC 14496-12:2012 原文，镜像：
  <https://raw.githubusercontent.com/wiki/ossrs/srs/doc/ISO_IEC_14496-12-base-format-2012.pdf>。
  SHA-256 `96d293519651696a6690f1e3b92b1097140edab1ca34ebd47f79d2c805959a96`。
  核对 §4.2 Box、§8.4 媒体、§8.5 样本描述、§8.6.1 stts、§8.6.6 elst、
  §8.7 数据引用/大小/分块/偏移表。镜像保存的出版物不等于镜像作者拥有标准版权。
- 编辑结束在音频采样点之间时，L2 不静默向下取整丢样本：若结束早于媒体末尾则明确拒绝；
  粗电影时钟使结束超过媒体末尾时截到已声明媒体末尾。没有编辑表时不凭空修剪首尾静音。

## L3：AAC-LC

- ISO/IEC 14496-3:2001 完整原文：
  <https://ossrs.net/lts/zh-cn/assets/files/ISO_IEC_14496-3-AAC-2001-7f4d0b3622b322cb72c78f85d91c449f.pdf>。
  SHA256 `96bc11c0eeac1d2b597f5963428b0a308c872f5f1f0b24574ed5a6f530540edc`。
  Huffman 与 scalefactor-band ROM 由 Annex4.A 和表4.73–4.85提取，前缀树检查完整性，
  1,362码字和所有截断前缀有测试；生成器记录并核对输入 PDF 哈希。
- ISO/IEC 14496-3:2009 完整原文（补充后续语法及工具修正）：
  <https://xdksx.github.io/2022/04/09/live-flv/ISO14496-3-2009.pdf>。
  SHA256 `913b72c340ba90bc9f4fc3bbc2edad8005369076c78a51f147bbbbbe6b5cf20d`。
  核对 Part1 AudioSpecificConfig 的显式采样率、7350Hz和 SBR 关闭信号；Part4 PNS
  使用随机向量的实际平方和归一化，不能沿用2001版本中旧的幅度描述。
- 窗、余弦、逆量化与 TNS 反射系数按上述公式离线生成整数 ROM；生产解码代码不运算浮点。
  `cargo xtask gen-aac-tables` 不读取任何第三方生产解码器源码。工具随机算法和固定点计算另行实现。
- ISO/IEC 14496-26:2024 官方目录：<https://www.iso.org/standard/86376.html>；
  电子附录：<https://standards.iso.org/iso-iec/14496/-26/ed-2/en/>。
  §7.1.2.2.1 数值门槛按标准 K=16 记录于 L3 任务卡，不把实际解码对比说成已获得认证。
  全量 MD5 清单 SHA256 `865521883bbc19db177c71c00fcb57bd3619a8ae73a05a21532c3fc22cc13e92`。
  `cargo xtask fetch-iso` 只下载选定 ZIP 成员并核对官方 MD5；原测试向量放在被忽略的本地目录。
  不随插件分发标准全文或 ISO 测试集。

## L4：Layer III / MP3（2026-10-18）

- CD/DIS 11172-3，SRS 镜像正文46页（文件名虽标1993，实际页眉仍为草案身份）：
  <https://ossrs.net/lts/zh-cn/assets/files/ISO_IEC_11172-3-MP3-1993-7e218e3ec360c25149d36152c4e02f08.pdf>。
  本地 `mpeg1-audio-1993.pdf` SHA256
  `a91dff423d0958667d72d6646219f4a54c0d1f0094e73860b29503bd5b2c7cec`。
  仅取得正文，不含完整附件，不能称完整出版版；核对 requant 的 global_gain-210、
  side-info、位流和工具次序。
- ISO CD 11172-3 草案183页，含 Annex B：
  <https://courses.e-ce.uth.gr/CE401/tree_menu/tutorials/MPEG1/MPEG1_3.PDF>。
  SHA256 `f09976ca845ea3d28dd48f58417bcd40c1cfb0a6a52fcde09ddd3e819f29d6ee`。
  仅用于合成窗口表交叉核对和附录矩阵公式；该草案逆量化常数64与原作者文档的210不同，
  不把草案当最终算法依据。原页已渲染核对矩阵公式。
- Martin Sieler / Ralph Sperschneider，MPEG Layer3 Bitstream Syntax and Decoding，
  Issue1.2，1997-03-04，83页（当前PDF为后续转换版本）：
  <https://mp3guessenc.sourceforge.io/MPEG%20Layer3%20Bitstream%20Syntax%20and%20Decoding.pdf>。
  SHA256 `9bca5f486a71ab159db1270901357b2a20d0c3a8c02c4ac521f8bb3f3d3910a6`。
  原作者技术文档，不冒称 ISO 出版物。码本、频带、LSF 分区/强度和2.5扩展取此原文；
  D[512] 与 CD 附件逐项一致。部分显示公式在现有转换PDF原页中也缺失，未凭空补作原文。
  `cargo xtask gen-mp3-tables` 锁定上述两个完整表格来源哈希，验证前缀树、维度和带边界。
  余弦、窗、逆量化等 ROM 依数学公式离线生成，没有读取第三方生产解码器源码。
- LAME 原作者编码器的标签写入与前端裁剪约定，仅作元数据协议参考，不链接/分发其源码：
  <https://raw.githubusercontent.com/lameproject/lame/master/libmp3lame/VbrTag.c>，SHA256
  `a009faccebb35a3d994a42af39863cbb36a7185f95fa3c3d0cb679d0c3110cfc`；
  <https://raw.githubusercontent.com/lameproject/lame/master/frontend/get_audio.c>，SHA256
  `9f9a5f48a6ea110c2500f02dafbe83cba5d7ac206dc8968a5214230bdbf01091`。
  master 的取得内容以上述哈希固定；核对 Xing 偏移、Tag CRC、delay/padding与528+1约定。
- FFmpeg 官方 n6.1.1 的 MP3 **编码容器写入器**：
  <https://raw.githubusercontent.com/FFmpeg/FFmpeg/n6.1.1/libavformat/mp3enc.c>，SHA256
  `42481c093051a1c2327b7d17977ff5aba5cfcc320a6cc9138a573daefe945a9f`。
  仅核对 Lavc/Lavf 单声道标签 CRC 的固定190字节写入范围与零填充，不复制或调用解码实现。
- ISO 官方电子附录同 L3 的清单与地址；选定 `compressedMpeg12/add-opt/l3_*.mpg` 和
  对应 `referencesWav/l3_*.wav`。`cargo xtask fetch-iso compressedMpeg12 ...` 取得源文件，
  `referencesWav` 取得参考，再运行 `cargo xtask verify-iso mp3`。
  全文、ISO 测试向量、派生 PCM 以及参考编码器源码只保留于被忽略的本地目录。
  ISO/IEC 11172-4 的完整出版物未取得；本阶段采用任务卡声明的严格 RMS/peak 门槛，
  不将这些数值测试说成标准认证。
