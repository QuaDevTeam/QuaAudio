<h1 align="center">
  <a href="https://audio.quaengine.com/">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="assets/brand/readme-dark.png">
      <img src="assets/brand/readme-light.png" width="100%" alt="QuaAudio · IntMDCT、空间 VBR 与 .qaab 固实包 · 海青玻璃风铃">
    </picture>
  </a>
</h1>

<p align="center"><b>面向 QuaEngine 的 Cleanroom 频谱无损与空间感知音频编解码器。</b><br>
确定性 IntMDCT 无损压缩、全频带双耳空间 VBR 与跨音轨固实 <code>.qaab</code> 音频包，原生运行于 Rust、WASM 与 Quack。</p>

<p align="center"><a href="https://audio.quaengine.com/">在线示例</a> · <a href="https://audio.quaengine.com/docs/typescript/">TypeScript 与 WebAudio</a> · <a href="https://audio.quaengine.com/docs/rust/">Rust 与流式解码</a> · <a href="https://audio.quaengine.com/docs/quack/">Quack 固实包</a> · <a href="https://audio.quaengine.com/docs/api/">API 参考</a> · <a href="CLEANROOM.md">Cleanroom 说明</a> · <a href="README.md">English</a></p>

## 在 TypeScript 与 WebAudio 中编码与播放

```ts
import { encodePcmToQuaAudio, inspectQuaAudio } from '@quajs/quaaudio'
import { decodeQuaAudioToAudioBuffer } from '@quajs/quaaudio/web-audio'

// 1. 默认：确定性 Q24 IntMDCT 频谱无损 + 帧簇固实压缩
const lossless = await encodePcmToQuaAudio(pcmInt16, { sampleRate: 48000, channels: 2 })

// 2. 全频带双耳空间感知 VBR，目标压缩比 12:1
const spatialVbr = await encodePcmToQuaAudio(pcmFloat32, {
  sampleRate: 48000,
  channels: 2,
  mode: 'lossy',
  targetRatio: 12,
})

const info = inspectQuaAudio(spatialVbr)
// 同时兼容独立 .qaa 流与 QAAR 固实包引用桩，直接输出 WebAudio AudioBuffer
const buffer = await decodeQuaAudioToAudioBuffer(audioCtx, lossless, loadBankAsset)
```

`@quajs/quaaudio` 将编译好的 Cleanroom WebAssembly 引擎内联打包在 ESM 模块内，在浏览器、Node.js（`>= 20`）和 Cloudflare Workers 中无需配置额外 `.wasm` 静态路由即可运行；配合 `@quajs/quaaudio/header` 可在零 WASM 条件下解析头部，配合 `@quajs/quaaudio/assets` 可按需输出标准 WAV。详见 [TypeScript 与 WebAudio 指南](https://audio.quaengine.com/docs/typescript/)。

## 在 Rust 中编码、流式解码与挂载固实包

```rust
use std::sync::Arc;
use quaaudio::{
    encode_lossless_qaa, QaaStreamDecoder, QuaAudioError,
    SamplePrecision, SolidBankArchive,
};

pub fn stream_and_serve(pcm: &[i32], bank_bytes: Arc<[u8]>) -> Result<Vec<f32>, QuaAudioError> {
    let qaa = encode_lossless_qaa(pcm, 2, 48_000, SamplePrecision::Int16, true)?;
    let mut stream = QaaStreamDecoder::new(Arc::from(qaa))?;
    stream.seek_to_sample(24_000)?;
    let mut out = vec![0.0f32; 2048];
    stream.read_interleaved_f32(&mut out)?;

    let archive = SolidBankArchive::open(bank_bytes)?;
    let _voice = archive.decode_track("voice/ch01/001.ogg")?;
    Ok(out)
}
```

`quaaudio` crate 零第三方依赖。`QaaStreamDecoder` 仅读取 48 字节 `QaaHeader` 与簇索引表，即可在受限内存中按 ~1.36 秒簇逐段解码长篇 BGM 并保持跨簇 TDAC 重叠连续；`SolidBankArchive` 内建 `O(1)` 音轨索引与 2 槽位已解压固实块 LRU 缓存。详见 [Rust 与流式解码指南](https://audio.quaengine.com/docs/rust/)。

## 通过 Quack 自动化固实打包

```ts
import { defineConfig } from '@quajs/quack'

export default defineConfig({
  source: './assets',
  output: './dist/game.qpk',
  format: 'qpk',
  // 默认：短音轨 (<15s) 跨文件 .qaab 固实分片 + QAAR 指针，长音轨 (>=15s) 独立 .qaa 流式播放
  solidAudio: true,
  // 或指定目标压缩率的听感空间 VBR 打包：
  // solidAudio: { mode: 'lossy', targetRatio: 12 },
})
```

打包器会按语种与目录分组，使用 32 频带 Bark 声学指纹执行贪心最近邻 TSP 重排，并将结果写入 `data/__quaaudio__/solid.qaab` 分片，同时在原始逻辑路径写回紧凑 `QAAR` 引用桩——QuaScript（`.qs`）中的 `@PlayBGM`、`@PlayVoice` 路径无需任何修改。详见 [Quack 资产打包](https://audio.quaengine.com/docs/quack/) 与 [容器格式规范](https://audio.quaengine.com/docs/formats/)。

## 模式对比与 V2 基准测试亮点

| 目标场景 | 容器格式 | 核心技术路径 | 适用特点 |
| --- | --- | --- | --- |
| 频谱无损单轨 | `.qaa`（`QAA1`） | 三步剪切 `IntMDCT`（`Q24` 定点三角）+ 6 级空白/M-S/频带省略 + `LPC-8` 竞选 | 跨 `x86_64` / `aarch64` / `wasm32` 100% 逐比特无损（`maxAbsDiff = 0`），长 BGM 流式解码 |
| 听感空间 VBR | `.qaa`（`QAA1`） | 全频带 Princen-Bradley MDCT + Bark/Terhardt 掩蔽 + `<2.6 kHz` ITD / `>2.6 kHz` `QAA-Spatial` | 精确逼近 `8:1`–`24:1` 目标压缩比，保留 12–22 kHz 高频空气感与双耳宽广声场 |
| 多音轨固实库 | `.qaab` + `QAAR` | Bark 声学指纹 TSP 重排 + 256 项 LBG 包络码本 + 3 流 Lazy LZ77 + `mag_ctx8` rANS（1 MiB 窗口） | Galgame 角色台词、UI 音效与多变体环境音集合 |

由 `pnpm run bench` 实测（V2，48 kHz 立体声）：

| 基准项目 | QuaAudio V2 | 对照结果 |
| --- | --- | --- |
| 角色台词无损压缩（4 秒，768,044 B WAV） | **48,003 B（`16.00×`，`maxAbsDiff = 0`）** | FLAC-8：`52,583 B`（`14.61×`）— **体积再小 8.7%** |
| 12 条交错角色台词固实包（2,304,528 B WAV） | **固实 `.qaab` `75,969 B`（`30.34×`）** | 独立 `.qaa` 合计：`155,028 B`（`14.87×`）— **额外节省 -51.0%** |
| 空间 VBR `12:1`（~128 kbps，3 秒母带） | **`12.03×`（`47,899 B`）**，高频保持 `+0.10 dB`，HF LSD **`10.20 dB`**，ILD 误差 `0.10 dB` | HF LSD：MP3 `58.61 dB`、Vorbis `42.64 dB`、Opus `14.96 dB` |
| 空间 VBR `16:1`（~95 kbps，3 秒母带） | **`16.21×`（`35,528 B`）**，高频保持 `-0.10 dB`，HF LSD **`11.08 dB`**，ILD 误差 `0.12 dB` | HF LSD：MP3 `64.48 dB`、Vorbis `42.64 dB`、Opus `15.72 dB` |
| 空间 VBR `24:1`（~66 kbps，3 秒母带） | **`23.43×`（`24,588 B`）**，高频保持 `+0.17 dB`，HF LSD **`12.24 dB`** | MP3：`-91.61 dB` 强切高频（`83.20 dB` LSD） |

## 命令行与本地验证

```sh
# CLI 工具（native/src/bin/quaaudio.rs）
quaaudio encode input.wav -o output.qaa                  # 默认频谱无损编码
quaaudio encode input.wav -o output.qaa --lossy --ratio 12
quaaudio bank ./assets/audio -o ./dist/audio.qaab
quaaudio info ./dist/audio.qaab

# 构建 WASM 并运行完整 JS + Rust 测试套件
pnpm install --frozen-lockfile
pnpm run build:wasm
pnpm test
pnpm run bench
cargo test --locked --manifest-path native/Cargo.toml
```

Cleanroom 数学推导依据见 [CLEANROOM.md](CLEANROOM.md)，文档站本地开发与部署见 [docs/README.md](docs/README.md)，开源许可见 [Apache 2.0](LICENSE)。
