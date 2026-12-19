---
title: "CLI reference"
description: "Build and run the quaaudio binary: encode/decode .qaa tracks, build multi-track .qaab solid banks, extract clips, and inspect headers."
image: "/brand/quaaudio.png"
order: 4
---

The native Rust `quaaudio` CLI source is located at `native/src/bin/quaaudio.rs`.

## Building the binary

```sh
cargo build --release --manifest-path native/Cargo.toml --bin quaaudio
# Binary emitted at native/target/release/quaaudio
```

## Command summary

Both `encode` and `bank` accept `--high-compression`. This offline option spends more time trying lossless predictors. VBR output can exceed the requested compression ratio with identical decoded PCM to the standard level.

```text
quaaudio encode <input> -o <output.qaa> [--lossless | --lossy] [--ratio <N>] [--high-compression] [--no-solid]
quaaudio decode <input.qaa> -o <output.wav>
quaaudio bank <dir_or_files...> -o <output.qaab> [--lossless | --lossy] [--ratio <N>] [--high-compression]
quaaudio extract <input.qaab> <track_key> -o <output.wav>
quaaudio info <input.qaa|input.qaab>
```

## Subcommands

### `encode`: compress one track to `.qaa`

```sh
# Lossless (default): 8/16/24/32-bit integer and 32-bit float WAV, bit-exact
quaaudio encode input.wav -o output.qaa

# Perceptual spatial VBR targeting 12:1 compression
quaaudio encode master.wav -o bgm.qaa --lossy --ratio 12

# Transcode non-WAV sources (.flac, .ogg, .mp3, .m4a) via ffmpeg in PATH
quaaudio encode voice.flac -o voice.qaa
```

- `--lossless`: Reversible integer spectral coding (default).
- `--lossy` / `--vbr`: Perceptual spatial VBR mode.
- `--ratio <N>` / `--target-ratio <N>`: Target compression ratio relative to uncompressed PCM (default `8.0`).
- `--no-solid`: Disable intra-cluster LZ77 + rANS compression.

### `decode`: restore `.qaa` to WAV

```sh
quaaudio decode output.qaa -o restored.wav
```

Restores lossless integer tracks at exact bit depth (`Int8`, `Int16`, `Int24`) and VBR tracks via `write_wav_exact`.

### `bank`: build a multi-track `.qaab` archive

```sh
# Recursively collect audio assets under ./assets/audio using relative paths as track keys
quaaudio bank ./assets/audio -o ./dist/audio.qaab

# Pack in 12:1 spatial VBR with a shared 256-entry LBG envelope codebook
quaaudio bank ./voice ./sfx -o ./dist/voice_vbr.qaab --lossy --ratio 12
```

Directories are scanned recursively for `wav`, `ogg`, `mp3`, `flac`, `aac`, `m4a`, `opus`, and `qaa` files, normalizing relative paths with forward slashes as track keys.

### `extract`: extract one track from a `.qaab` bank

```sh
quaaudio extract ./dist/audio.qaab "ch01/001.wav" -o ./out/001.wav
```

### `info`: inspect `.qaa` or `.qaab` metadata

```sh
quaaudio info ./dist/audio.qaab
```

Displays version, codec mode, channel count, sample rate, sample precision, sample counts (including elided leading and trailing silence), or the full track directory and solid chunk assignments for a `.qaab` bank.
