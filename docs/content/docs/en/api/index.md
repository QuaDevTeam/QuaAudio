---
title: "API Reference"
navTitle: "API Reference"
description: "Complete API reference covering all @quajs/quaaudio TypeScript subpaths and the native Rust quaaudio crate."
image: "/brand/quaaudio.png"
order: 8
---

This section documents every public function, type, struct, and enum exposed by the `@quajs/quaaudio` npm package and the `quaaudio` Rust crate.

## Reference pages

- [**TypeScript / WASM API Reference**](/docs/en/api/typescript) — Every export across `@quajs/quaaudio`, `./web-audio`, `./assets`, `./quack`, and `./header`.
- [**Rust API Reference**](/docs/en/api/rust) — Every public module, struct, enum, and function in the `quaaudio` crate.

## Package & crate summary

### TypeScript (`@quajs/quaaudio`)

| Subpath | Target | Key exports |
| --- | --- | --- |
| `@quajs/quaaudio` | Browser / Node / Worker | `encodeWavToQuaAudio`, `encodePcmToQuaAudio`, `decodeQuaAudio`, `decodeSolidBankTrack`, `unmountSolidBank`, `buildSolidBankFromWavs`, `encodeDecodedToWav` |
| `@quajs/quaaudio/web-audio` | Browser WebAudio | `createAudioBufferFromDecoded`, `decodeQuaAudioToAudioBuffer`, `isQuaAudioPayload` |
| `@quajs/quaaudio/assets` | Generic JS / legacy hosts | `resolveQuaAudioToWavBytes` |
| `@quajs/quaaudio/quack` | Node.js build pipelines | `packAudioAssetsIntoSolidBank`, `QuaAudioPlugin`, `transcodeAudioBufferToQaa`, `decodeSourceAudioToWavBytes`, `formatSolidBankShardName` |
| `@quajs/quaaudio/header` | Bare JS / QuickJS | `inspectQuaAudio`, `parseQuaAudioPointer`, `createQuaAudioPointer`, `isQuaAudio`, `isQuaAudioBank`, `isQuaAudioPointer`, `isQuaAudioPayload` |

### Rust (`quaaudio` crate)

| Module | Key exports |
| --- | --- |
| `quaaudio` (crate root) | `decode_qaa`, `pcm_i32_to_f32`, plus re-exports from every submodule below |
| `quaaudio::format` | `QaaHeader`, `ClusterEntry`, `QaarPointer`, `CodecMode`, `SamplePrecision`, `QuaAudioError`, `is_qaa`/`is_qaab`/`is_qaar` |
| `quaaudio::lossless` | `encode_lossless_qaa`, `decode_lossless_qaa` |
| `quaaudio::lossy` | `encode_lossy_vbr_qaa`, `decode_lossy_vbr_qaa` |
| `quaaudio::stream` | `QaaStreamDecoder` (`new`, `header`, `sample_cursor`, `seek_to_sample`, `read_interleaved_f32`) |
| `quaaudio::bank` | `build_solid_bank`, `decode_bank_track`, `list_solid_bank`, `create_qaar_stub`, `SolidBankArchive`, `BankTrackInput`, `BankTrackMeta`, `DecodedAudio` |
| `quaaudio::wav` | `parse_wav`, `write_wav_exact`, `write_wav_pcm16`, `WavData` |
