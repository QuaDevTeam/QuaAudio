---
title: "CLI 工具手册"
description: "编译并运行 quaaudio 命令行工具：单文件编解码、多目录 .qaab 固实打包、单轨提取与容器信息查看。"
image: "/brand/quaaudio.png"
order: 4
---

原生 Rust 命令行工具 `quaaudio` 的源码位于 `native/src/bin/quaaudio.rs`。

## 编译 CLI

```sh
cargo build --release --manifest-path native/Cargo.toml --bin quaaudio
# 编译产物位于 native/target/release/quaaudio
```

## 命令速查

`encode` 与 `bank` 都支持 `--high-compression`。这个离线选项会花更多时间尝试无损预测器。VBR 实际压缩比可能超过目标值，解码 PCM 与默认档一致。

```text
quaaudio encode <input> -o <output.qaa> [--lossless | --lossy] [--ratio <N>] [--high-compression] [--no-solid]
quaaudio decode <input.qaa> -o <output.wav>
quaaudio bank <dir_or_files...> -o <output.qaab> [--lossless | --lossy] [--ratio <N>] [--high-compression]
quaaudio extract <input.qaab> <track_key> -o <output.wav>
quaaudio info <input.qaa|input.qaab>
```

## 子命令详解

### `encode`：编码单条音频为 `.qaa`

```sh
# 默认无损压缩 + 固实簇：8/16/24/32-bit 整数与 32-bit 浮点 WAV 逐比特还原
quaaudio encode input.wav -o output.qaa

# 听感空间 VBR，目标压缩比 12:1
quaaudio encode master.wav -o bgm.qaa --lossy --ratio 12

# 非 WAV 输入（FLAC / OGG / MP3 / M4A）会调用 PATH 中的 ffmpeg 解码为 24-bit PCM 后编码
quaaudio encode voice.flac -o voice.qaa
```

- `--lossless`：启用无损（默认）。
- `--lossy` / `--vbr`：启用听感空间 VBR。
- `--ratio <N>` / `--target-ratio <N>`：指定目标压缩比，默认 `8.0`。
- `--no-solid`：关闭单轨帧簇内的跨帧 LZ77 + rANS 压缩。

### `decode`：将 `.qaa` 解码为 WAV

```sh
quaaudio decode output.qaa -o restored.wav
```

无损模式按原始精度（8 / 16 / 24-bit）写回 RIFF/WAVE；有损 VBR 模式通过 `write_wav_exact` 写出对应位深或 32-bit 浮点 WAV。

### `bank`：打包多音轨 `.qaab` 固实音频库

```sh
# 递归扫描 ./assets/audio 下受支持的音频文件，保留相对路径作为 track_key
quaaudio bank ./assets/audio -o ./dist/audio.qaab

# 指定多个目录或文件，以 12:1 空间 VBR 打包（自动训练共享 256 项 LBG 包络码本）
quaaudio bank ./voice ./sfx -o ./dist/voice_vbr.qaab --lossy --ratio 12
```

传入目录时，CLI 会递归收集扩展名为 `wav`、`ogg`、`mp3`、`flac`、`aac`、`m4a`、`opus`、`qaa` 的文件并按字典序排列，以相对目录路径作为 `track_key`（分隔符统一为 `/`）。

### `extract`：从 `.qaab` 提取指定音轨

```sh
quaaudio extract ./dist/audio.qaab "ch01/001.wav" -o ./out/001.wav
```

### `info`：检查 `.qaa` 或 `.qaab` 元数据

```sh
quaaudio info ./dist/audio.qaab
```

对 `.qaa` 文件输出版本号、模式、声道数、采样率、位深、总采样数、被省略的首尾静音采样数与编码体积；对 `.qaab` 固实包列出内部全部音轨的 `key`、编码模式、采样率、声道数及所属 `solid_chunk_id`。
