<p align="center">
  <a href="https://audio.quaengine.com/en/">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="assets/brand/readme-dark.png">
      <img src="assets/brand/readme-light.png" width="100%" alt="QuaAudio · IntMDCT, Spatial VBR and Solid .qaab · a sea-glass fūrin wind chime">
    </picture>
  </a>
</p>

<p align="center"><b>Cleanroom lossless & perceptual spatial audio codec for QuaEngine.</b><br>
Bit-exact lossless for 8–32-bit integer and float PCM, full-bandwidth binaural VBR, and cross-track solid <code>.qaab</code> banks across Rust, WASM, and Quack.</p>

<p align="center"><a href="https://audio.quaengine.com/en/">Live demo</a> · <a href="https://audio.quaengine.com/docs/en/typescript/">TypeScript & WebAudio</a> · <a href="https://audio.quaengine.com/docs/en/rust/">Rust & streaming</a> · <a href="https://audio.quaengine.com/docs/en/quack/">Quack banks</a> · <a href="https://audio.quaengine.com/docs/en/api/">API Reference</a> · <a href="CLEANROOM.md">Cleanroom & IP</a> · <a href="README.zh-CN.md">简体中文</a></p>

Run `cargo add quaaudio` for the [Rust library](https://crates.io/crates/quaaudio), `cargo install quaaudio --locked` for the CLI or `pnpm add @quajs/quaaudio` for TypeScript.

## Encode and play in TypeScript & WebAudio

```ts
import { encodePcmToQuaAudio, inspectQuaAudio } from '@quajs/quaaudio'
import { decodeQuaAudioToAudioBuffer } from '@quajs/quaaudio/web-audio'

// Default: bit-exact lossless with solid frame clusters
const lossless = await encodePcmToQuaAudio(pcmInt16, { sampleRate: 48000, channels: 2 })

// Full-bandwidth binaural Spatial VBR: Constant-Quality (0..1) or ratio-targeted (e.g. 12:1)
const spatialVbr = await encodePcmToQuaAudio(pcmFloat32, {
  sampleRate: 48000,
  channels: 2,
  mode: 'lossy',
  quality: 0.65, // or targetRatio: 12
})

const info = inspectQuaAudio(spatialVbr)
// Decodes both standalone .qaa streams and QAAR solid-bank pointer stubs
const buffer = await decodeQuaAudioToAudioBuffer(audioCtx, lossless, loadBankAsset)
```

`@quajs/quaaudio` embeds its deterministic WebAssembly engine inline, so no external `.wasm` fetch configuration is needed in browsers, Node.js (`>= 20`), or Cloudflare Workers. Use `@quajs/quaaudio/header` for zero-WASM header inspection and `@quajs/quaaudio/assets` for WAV fallback resolution. See the [TypeScript & WebAudio guide](https://audio.quaengine.com/docs/en/typescript/).

For playback, import `decodeQuaAudio` and `decodeSolidBankTrack` from `@quajs/quaaudio/decoder`. The `/web-audio` and `/assets` entries also use this smaller decoder. Encoding defaults to `compressionLevel: 'standard'`. Use `compressionLevel: 'high'` for offline builds, or pass `--high-compression` to the CLI. High tries extra lossless predictors and can exceed a VBR target ratio while preserving the same decoded samples.

## Encode, stream, and mount banks in Rust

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

The `quaaudio` crate compiles with no third-party dependencies. `QaaStreamDecoder` reads only the 48-byte `QaaHeader` and the 20-byte-per-cluster seek table to decode one active ~1.36s cluster at a time while maintaining TDAC overlap continuity, and `SolidBankArchive` keeps an `O(1)` track index with a 2-slot LRU cache of decompressed solid chunks. See the [Rust & streaming guide](https://audio.quaengine.com/docs/en/rust/).

## Bundle solid audio banks with Quack

```ts
import { defineConfig } from '@quajs/quack'

export default defineConfig({
  source: './assets',
  output: './dist/game.qpk',
  format: 'qpk',
  // Lossless cross-track .qaab solid shards + QAAR stubs (< 15s) & streaming .qaa (>= 15s)
  solidAudio: true,
  // Or perceptual Spatial VBR (Constant-Quality 0..1 or targetRatio):
  // solidAudio: { mode: 'lossy', quality: 0.65 },
})
```

Short clips (`< 15s` by default) are grouped by directory and locale, ordered by 32-band Bark spectral fingerprint TSP, and packed into `data/__quaaudio__/solid.qaab` shards with compact `QAAR` stubs left at original paths so QuaScript (`@PlayBGM`, `@PlayVoice`) references stay unchanged. See [Quack bundling](https://audio.quaengine.com/docs/en/quack/) and the [binary format spec](https://audio.quaengine.com/docs/en/formats/).

## Modes, containers & benchmarks

| Target | Container | Core mechanism | Best for |
| --- | --- | --- | --- |
| Lossless single track | `.qaa` (`QAA1`) | Adaptive-block LPC (order <= 32) + `L/R`/`M/S`/`L/S`/`R/S` stereo + context-modeled rANS, silence and wasted-bit elision | 8/16/24/32-bit int and 32-bit float at any sample rate, bit-exact on `x86_64` / `aarch64` / `wasm32` (`maxAbsDiff = 0`), long BGM streaming |
| Spatial VBR track | `.qaa` (`QAA1`) | Full-Nyquist Princen-Bradley MDCT + absolute-dBFS Bark/Terhardt water-filling + unbiased UTQ + full-band ILD / `< 1.5 kHz` ITD / `> 1.5 kHz` `QAA-Spatial` | Constant-Quality VBR (`quality: 0..1`) or ratio-targeted distribution (`8:1`–`24:1`) preserving bass punch, 12–22 kHz air, and stereo width |
| Multi-track bank | `.qaab` + `QAAR` | Bark TSP ordering + 256-entry LBG envelope VQ + 3-stream Lazy LZ77 + `mag_ctx8` rANS (1 MiB window) | Dialogue lines, SFX cues, and repeated character voices |

Measured by `pnpm run bench` (48 kHz stereo):

| Benchmark | QuaAudio | Reference comparison |
| --- | --- | --- |
| Synthetic voice (4s, 768,044 B WAV) | 31,917 B (`24.06×`, `maxAbsDiff = 0`) | FLAC-8: 52,583 B (`14.61×`), 39.3% smaller |
| 12-clip interleaved character bank (2,304,528 B WAV) | Solid `.qaab` 25,096 B (`91.83×`) | Separate `.qaa`: 75,168 B (`30.66×`), 66.6% smaller |
| Spatial VBR `12:1` (~129 kbps, 3s master) | `11.94×` (48,244 B), SNR `+14.38 dB`, HF `+0.20 dB`, LSD `9.08 dB`, ILD err `0.08 dB` | SNR / HF LSD: MP3 `+12.39 dB` / `58.61 dB`, Vorbis `+16.51 dB` / `42.64 dB`, Opus `+21.17 dB` / `14.91 dB` |
| Spatial VBR `16:1` (~95 kbps, 3s master) | `16.14×` (35,680 B), SNR `+12.29 dB`, HF `+0.31 dB`, LSD `10.16 dB`, ILD err `0.10 dB` | SNR / HF LSD: MP3 `+11.95 dB` / `64.48 dB`, Vorbis `+16.51 dB` / `42.64 dB`, Opus `+18.83 dB` / `15.72 dB` |
| Spatial VBR `24:1` (~63 kbps, 3s master) | `24.37×` (23,640 B), SNR `+9.71 dB`, HF `+0.41 dB`, LSD `12.52 dB`, ILD err `0.04 dB` | MP3: `-91.61 dB` brickwall (`83.20 dB` LSD) |

The bank fixture repeats four synthetic waveforms three times each. With `pnpm run bench --high-compression`, the bank takes 8,167 B and the 4s clip takes 31,737 B. Savings depend on the signal and the amount of repetition.

## CLI, develop & verify

```sh
# CLI workflows (native/src/bin/quaaudio.rs)
quaaudio encode input.wav -o output.qaa                  # Lossless (default)
quaaudio encode input.wav -o output.qaa --lossy --quality 0.65
quaaudio encode input.wav -o output.qaa --lossy --ratio 12
quaaudio bank ./assets/audio -o ./dist/audio.qaab
quaaudio info ./dist/audio.qaab

# Build WASM & verify JS + Rust suites
pnpm install --frozen-lockfile
pnpm run build:wasm
pnpm test
pnpm run bench
cargo test --locked --manifest-path native/Cargo.toml
```

See [CLEANROOM.md](CLEANROOM.md) for mathematical provenance, [docs/README.md](docs/README.md) for documentation site workflows, and [LICENSE](LICENSE) for Apache-2.0 licensing.
