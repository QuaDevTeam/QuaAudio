<h1 align="center">
  <a href="https://audio.quaengine.com/en/">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="assets/brand/readme-dark.png">
      <img src="assets/brand/readme-light.png" width="100%" alt="QuaAudio · IntMDCT, Spatial VBR and Solid .qaab · a sea-glass fūrin wind chime">
    </picture>
  </a>
</h1>

<p align="center"><b>Cleanroom spectral lossless & perceptual spatial audio codec for QuaEngine.</b><br>
Bit-exact IntMDCT lossless, full-bandwidth binaural VBR, and cross-track solid <code>.qaab</code> banks across Rust, WASM, and Quack.</p>

<p align="center"><a href="https://audio.quaengine.com/en/">Live specimen</a> · <a href="https://audio.quaengine.com/docs/en/typescript/">TypeScript & WebAudio</a> · <a href="https://audio.quaengine.com/docs/en/rust/">Rust & streaming</a> · <a href="https://audio.quaengine.com/docs/en/quack/">Quack banks</a> · <a href="https://audio.quaengine.com/docs/en/api/">API Reference</a> · <a href="CLEANROOM.md">Cleanroom & IP</a> · <a href="README.zh-CN.md">简体中文</a></p>

## Encode and play in TypeScript & WebAudio

```ts
import { encodePcmToQuaAudio, inspectQuaAudio } from '@quajs/quaaudio'
import { decodeQuaAudioToAudioBuffer } from '@quajs/quaaudio/web-audio'

// 1. Default: bit-exact Q24 IntMDCT spectral lossless + solid clusters
const lossless = await encodePcmToQuaAudio(pcmInt16, { sampleRate: 48000, channels: 2 })

// 2. Full-bandwidth binaural Spatial VBR targeting 12:1 compression
const spatialVbr = await encodePcmToQuaAudio(pcmFloat32, {
  sampleRate: 48000,
  channels: 2,
  mode: 'lossy',
  targetRatio: 12,
})

const info = inspectQuaAudio(spatialVbr)
// Decodes both standalone .qaa streams and QAAR solid-bank pointer stubs
const buffer = await decodeQuaAudioToAudioBuffer(audioCtx, lossless, loadBankAsset)
```

`@quajs/quaaudio` embeds its deterministic WebAssembly engine inline—no external `.wasm` fetch setup is required in browsers, Node.js (`>= 20`), or Cloudflare Workers. Use `@quajs/quaaudio/header` for zero-WASM container inspection and `@quajs/quaaudio/assets` for WAV fallback resolution. See the [TypeScript & WebAudio guide](https://audio.quaengine.com/docs/en/typescript/).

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

The `quaaudio` crate compiles with zero third-party crates. `QaaStreamDecoder` opens `.qaa` files via their 48-byte `QaaHeader` and 20-byte-per-cluster seek table to decode one active ~1.36s cluster at a time while preserving TDAC overlap continuity, and `SolidBankArchive` keeps a 2-slot LRU cache of decompressed solid chunks. See the [Rust & streaming guide](https://audio.quaengine.com/docs/en/rust/).

## Bundle solid audio banks with Quack

```ts
import { defineConfig } from '@quajs/quack'

export default defineConfig({
  source: './assets',
  output: './dist/game.qpk',
  format: 'qpk',
  // Lossless cross-track .qaab solid shards + QAAR stubs (< 15s) & streaming .qaa (>= 15s)
  solidAudio: true,
  // Or target a specific perceptual Spatial VBR ratio:
  // solidAudio: { mode: 'lossy', targetRatio: 12 },
})
```

Short clips (`< 15s` by default) are grouped by directory and locale, ordered by 32-band Bark spectral fingerprint TSP, and packed into `data/__quaaudio__/solid.qaab` shards with compact `QAAR` stubs left at original paths so QuaScript (`@PlayBGM`, `@PlayVoice`) references stay unchanged. See [Quack bundling](https://audio.quaengine.com/docs/en/quack/) and the [binary format spec](https://audio.quaengine.com/docs/en/formats/).

## Modes, containers & V2 benchmarks

| Target | Container | Core mechanism | Best for |
| --- | --- | --- | --- |
| Lossless single track | `.qaa` (`QAA1`) | 3-shear `IntMDCT` (`Q24` trig) + 6-stage silence/M-S/band elision + `LPC-8` competition | Archival, `x86_64` / `aarch64` / `wasm32` bit-exact parity (`maxAbsDiff = 0`), long BGM streaming |
| Spatial VBR track | `.qaa` (`QAA1`) | Full-Nyquist Princen-Bradley MDCT + Bark/Terhardt masking + `< 2.6 kHz` ITD / `> 2.6 kHz` Gram-Schmidt `QAA-Spatial` | Ratio-targeted distribution (`8:1`–`24:1`) with crisp 12–22 kHz air and wide stereo field |
| Multi-track bank | `.qaab` + `QAAR` | Bark TSP ordering + 256-entry LBG envelope VQ + 3-stream Lazy LZ77 + `mag_ctx8` rANS (1 MiB window) | Dialogue lines, SFX cues, and repeated character voices |

Measured by `pnpm run bench` (V2, 48 kHz stereo):

| Benchmark | QuaAudio V2 | Reference comparison |
| --- | --- | --- |
| Lossless voice (4s, 768,044 B WAV) | **48,003 B (`16.00×`, `maxAbsDiff = 0`)** | FLAC-8: `52,583 B` (`14.61×`) — **8.7% smaller** |
| 12-clip interleaved character bank (2,304,528 B WAV) | **Solid `.qaab` `75,969 B` (`30.34×`)** | Separate `.qaa`: `155,028 B` (`14.87×`) — **-51.0% extra savings** |
| Spatial VBR `12:1` (~128 kbps, 3s master) | **`12.03×` (`47,899 B`)**, HF `+0.10 dB`, LSD **`10.20 dB`**, ILD err `0.10 dB` | HF LSD: MP3 `58.61 dB`, Vorbis `42.64 dB`, Opus `14.96 dB` |
| Spatial VBR `16:1` (~95 kbps, 3s master) | **`16.21×` (`35,528 B`)**, HF `-0.10 dB`, LSD **`11.08 dB`**, ILD err `0.12 dB` | HF LSD: MP3 `64.48 dB`, Vorbis `42.64 dB`, Opus `15.72 dB` |
| Spatial VBR `24:1` (~66 kbps, 3s master) | **`23.43×` (`24,588 B`)**, HF `+0.17 dB`, LSD **`12.24 dB`** | MP3: `-91.61 dB` brickwall (`83.20 dB` LSD) |

## CLI, develop & verify

```sh
# CLI workflows (native/src/bin/quaaudio.rs)
quaaudio encode input.wav -o output.qaa                  # Spectral lossless (default)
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
