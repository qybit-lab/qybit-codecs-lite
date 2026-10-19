# ALAC 格式依据

Apple 官方仓库：https://github.com/macosforge/alac
固定提交：c38887c5c5e64a4b31108733bd79ca9b2496d987

ALACMagicCookieDescription.txt 原文随 Apache-2.0 许可保存；LICENSE 同目录。
位流算法核对该固定提交的 codec/ALACDecoder.cpp、ag_dec.c、dp_dec.c、matrix_dec.c。
生产 Rust 是独立实现，不链接 C/C++ 或第三方生产解码器 crate。
