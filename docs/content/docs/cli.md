---
title: "CLI 工具手册"
description: "编译并运行 quaaudio 命令行工具：单文件编解码、多目录 .qaab 固实打包、单轨提取与容器信息查看。"
image: "/brand/quaaudio.png"
order: 4
---

原生 Rust 二进制 `quaaudio`（源码位于 `native/src/bin/quaaudio.rs`）提供五个子命令，可用于本地编码、解码回 WAV、批量压制 `.qaab` 固实音频包以及检视文件结构。

## 编译或安装 CLI

```sh
# Release 优化编译
cargo build --release --manifest-path native/Cargo.toml --bin quaaudio

# 二进制位于 native/target/release/quaaudio
```

## 命令速查

```text
quaaudio encode <input> -o <output.qaa> [--lossless | --lossy] [--ratio <N>] [--no-solid]
quaaudio decode <input.qaa> -o <output.wav>
quaaudio bank <dir_or_files...> -o <output.qaab> [--lossless | --lossy] [--ratio <N>]
quaaudio extract <input.qaab> <track_key> -o <output.wav>
quaaudio info <input.qaa|input.qaab>
```

## 子命令详解

### `encode`：编码单条音频为 `.qaa`

```sh
# 默认频谱无损压缩 + 固实簇
quaaudio encode input.wav -o output.qaa

# 听感空间 VBR，目标压缩比 12:1
quaaudio encode master.wav -o bgm.qaa --lossy --ratio 12

# 传入 FLAC / OGG / MP3 / M4A（自动调用 PATH 中的 ffmpeg 解码为 24-bit PCM 再编码）
quaaudio encode voice.flac -o voice.qaa
```

- `--lossless`：启用频谱无损（默认）。
- `--lossy` / `--vbr`：启用听感空间 VBR。
- `--ratio <N>` / `--target-ratio <N>`：指定目标压缩比，默认 `8.0`。
- `--no-solid`：关闭单轨帧簇内的跨帧 LZ77 + rANS 压缩。

### `decode`：将 `.qaa` 解码为精确 WAV

```sh
quaaudio decode output.qaa -o restored.wav
```

无损模式将按原始精度（8 / 16 / 24-bit）原样写回 RIFF/WAVE；有损 VBR 模式调用 `write_wav_exact` 写出对应位深或 32-bit 浮点 WAV。

### `bank`：打包多音轨 `.qaab` 固实音频库

```sh
# 递归扫描 ./assets/audio 下所有支持的音频文件，保留相对路径作为 track_key
quaaudio bank ./assets/audio -o ./dist/audio.qaab

# 指定多个目录或单独文件，以 12:1 空间 VBR 打包（会自动训练共享 256 项 LBG 包络码本）
quaaudio bank ./voice ./sfx -o ./dist/voice_vbr.qaab --lossy --ratio 12
```

当传入目录时，CLI 会递归扫描扩展名为 `wav`、`ogg`、`mp3`、`flac`、`aac`、`m4a`、`opus`、`qaa` 的文件并按字典序收集，以相对目录的路径作为 `track_key`（统一转换为 `/` 分隔符）。

### `extract`：从 `.qaab` 提取指定音轨

```sh
quaaudio extract ./dist/audio.qaab "ch01/001.wav" -o ./out/001.wav
```

### `info`：检查 `.qaa` 或 `.qaab` 元数据

```sh
quaaudio info ./dist/audio.qaab
```

对于 `.qaa` 文件，输出版本号、模式、声道数、采样率、位深、总采样数、被省略的首尾静音采样数与编码体积；对于 `.qaab` 固实包，列出包内全部音轨的 `key`、编码模式、采样率、声道数及所属 `solid_chunk_id`。
