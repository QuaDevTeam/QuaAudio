<p align="center">
  <a href="https://audio.quaengine.com/">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="assets/brand/readme-dark.png">
      <img src="assets/brand/readme-light.png" width="100%" alt="QuaAudio · IntMDCT、空间 VBR 与 .qaab 固实包 · 海青玻璃风铃">
    </picture>
  </a>
</p>

<p align="center"><b>面向 QuaEngine 的 Cleanroom 无损与双耳空间感知音频编解码器。</b><br>
提供 8–32-bit 整数与浮点 PCM 的逐比特无损压缩、全频带双耳空间 VBR 与跨音轨 <code>.qaab</code> 固实音频包，运行于 Rust、WASM 与 Quack。</p>

<p align="center"><a href="https://audio.quaengine.com/">在线示例</a> · <a href="https://audio.quaengine.com/docs/typescript/">TypeScript 与 WebAudio</a> · <a href="https://audio.quaengine.com/docs/rust/">Rust 与流式解码</a> · <a href="https://audio.quaengine.com/docs/quack/">Quack 固实包</a> · <a href="https://audio.quaengine.com/docs/api/">API 参考</a> · <a href="CLEANROOM.md">Cleanroom 说明</a> · <a href="README.md">English</a></p>

用 `cargo add quaaudio` 安装 [Rust 库](https://crates.io/crates/quaaudio)，用 `cargo install quaaudio --locked` 安装命令行工具。TypeScript 项目用 `pnpm add @quajs/quaaudio`。

## 在 TypeScript 与 WebAudio 中编码与播放

```ts
import { encodePcmToQuaAudio, inspectQuaAudio } from '@quajs/quaaudio'
import { decodeQuaAudioToAudioBuffer } from '@quajs/quaaudio/web-audio'

// 默认启用逐比特无损与帧簇固实压缩
const lossless = await encodePcmToQuaAudio(pcmInt16, { sampleRate: 48000, channels: 2 })

// 全频带双耳空间感知 VBR：支持恒定听感质量 (0..1) 或目标压缩比 (如 12:1)
const spatialVbr = await encodePcmToQuaAudio(pcmFloat32, {
  sampleRate: 48000,
  channels: 2,
  mode: 'lossy',
  quality: 0.65, // 或 targetRatio: 12
})

const info = inspectQuaAudio(spatialVbr)
// 支持独立 .qaa 流与 QAAR 固实包引用桩，输出 WebAudio AudioBuffer
const buffer = await decodeQuaAudioToAudioBuffer(audioCtx, lossless, loadBankAsset)
```

`@quajs/quaaudio` 将 WebAssembly 引擎内联打包在 ESM 模块内，在浏览器、Node.js（`>= 20`）和 Cloudflare Workers 中无需单独配置 `.wasm` 静态路由。`@quajs/quaaudio/header` 可在不加载 WASM 的情况下解析头部，`@quajs/quaaudio/assets` 用于按需输出标准 WAV。详见 [TypeScript 与 WebAudio 指南](https://audio.quaengine.com/docs/typescript/)。

只需回放时，可从 `@quajs/quaaudio/decoder` 导入 `decodeQuaAudio` 和 `decodeSolidBankTrack`。`/web-audio` 与 `/assets` 也使用精简解码器。编码默认采用 `compressionLevel: 'standard'`。离线打包可选 `compressionLevel: 'high'` 或 CLI 参数 `--high-compression`。高压缩档会额外尝试无损预测器，VBR 实际压缩比可能超过目标，解码采样与默认档一致。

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

`quaaudio` crate 不依赖第三方外部 crate。`QaaStreamDecoder` 只读取 48 字节 `QaaHeader` 与簇索引表即可按约 1.36 秒的簇逐段解码长音轨并保持跨簇 TDAC 重叠连续；`SolidBankArchive` 内置基于 `HashMap` 的 `O(1)` 音轨索引与 2 槽位已解压固实块 LRU 缓存。详见 [Rust 与流式解码指南](https://audio.quaengine.com/docs/rust/)。

## 通过 Quack 打包固实音频

```ts
import { defineConfig } from '@quajs/quack'

export default defineConfig({
  source: './assets',
  output: './dist/game.qpk',
  format: 'qpk',
  // 默认将短音轨 (<15s) 写入 .qaab 固实分片并留下 QAAR 引用桩，长音轨 (>=15s) 保留独立 .qaa
  solidAudio: true,
  // 也可开启恒定质量或指定目标压缩率的空间 VBR：
  // solidAudio: { mode: 'lossy', quality: 0.65 },
})
```

打包器按语种与目录分组，使用 32 频带 Bark 声学指纹执行贪心最近邻 TSP 重排并写入 `data/__quaaudio__/solid.qaab` 分片，同时在原逻辑路径写入紧凑 `QAAR` 引用桩，QuaScript（`.qs`）中的 `@PlayBGM`、`@PlayVoice` 路径无需修改。详见 [Quack 资产打包](https://audio.quaengine.com/docs/quack/) 与 [容器格式规范](https://audio.quaengine.com/docs/formats/)。

## 模式对比与基准数据

| 目标场景 | 容器格式 | 核心路径 | 适用特点 |
| --- | --- | --- | --- |
| 无损单轨 | `.qaa`（`QAA1`） | 自适应分块 LPC（最高 32 阶）+ `L/R`/`M/S`/`L/S`/`R/S` 立体声 + 上下文建模 rANS，静音与冗余低位省略 | 任意采样率的 8/16/24/32-bit 整数与 32-bit 浮点，跨 `x86_64` / `aarch64` / `wasm32` 逐比特无损（`maxAbsDiff = 0`），支持长 BGM 流式解码 |
| 听感空间 VBR | `.qaa`（`QAA1`） | 全频带 Princen-Bradley MDCT + 绝对 dBFS Bark/Terhardt 注水掩蔽 + 无偏 UTQ + 全频段 ILD / `<1.5 kHz` ITD / `>1.5 kHz` `QAA-Spatial` | 支持恒定质量 VBR（`quality: 0..1`）与 `8:1`–`24:1` 目标压缩比，兼顾低频饱满度、12–22 kHz 空气感与双耳声场 |
| 多音轨固实库 | `.qaab` + `QAAR` | Bark 声学指纹 TSP 重排 + 256 项 LBG 包络码本 + 3 流 Lazy LZ77 + `mag_ctx8` rANS（1 MiB 窗口） | 角色台词、UI 音效与多变体环境音集合 |

由 `pnpm run bench` 实测（48 kHz 立体声）：

| 基准项目 | QuaAudio | 对照结果 |
| --- | --- | --- |
| 合成台词无损压缩（4 秒，768,044 B WAV） | 31,917 B（`24.06×`，`maxAbsDiff = 0`） | FLAC-8：52,583 B（`14.61×`），比 FLAC-8 小 39.3% |
| 12 条交错角色台词固实包（2,304,528 B WAV） | 固实 `.qaab` 25,096 B（`91.83×`） | 独立 `.qaa` 合计：75,168 B（`30.66×`），比独立文件合计小 66.6% |
| 空间 VBR `12:1`（约 129 kbps，3 秒母带） | `11.94×`（48,244 B），SNR `+14.38 dB`，高频保持 `+0.20 dB`，HF LSD `9.08 dB`，ILD 误差 `0.08 dB` | SNR / HF LSD：MP3 `+12.39 dB` / `58.61 dB`、Vorbis `+16.51 dB` / `42.64 dB`、Opus `+21.17 dB` / `14.91 dB` |
| 空间 VBR `16:1`（约 95 kbps，3 秒母带） | `16.14×`（35,680 B），SNR `+12.29 dB`，高频保持 `+0.31 dB`，HF LSD `10.16 dB`，ILD 误差 `0.10 dB` | SNR / HF LSD：MP3 `+11.95 dB` / `64.48 dB`、Vorbis `+16.51 dB` / `42.64 dB`、Opus `+18.83 dB` / `15.72 dB` |
| 空间 VBR `24:1`（约 63 kbps，3 秒母带） | `24.37×`（23,640 B），SNR `+9.71 dB`，高频保持 `+0.41 dB`，HF LSD `12.52 dB`，ILD 误差 `0.04 dB` | MP3：`-91.61 dB` 低通截止（`83.20 dB` LSD） |

固实包样本由 4 种合成波形各重复 3 次组成。运行 `pnpm run bench --high-compression` 时，固实包为 8,167 B，4 秒单轨为 31,737 B。实际收益取决于素材的周期性和重复程度。

## 命令行与本地验证

```sh
# CLI 工具（native/src/bin/quaaudio.rs）
quaaudio encode input.wav -o output.qaa                  # 默认无损编码
quaaudio encode input.wav -o output.qaa --lossy --quality 0.65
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
