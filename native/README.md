# QuaAudio

Encode, decode and stream QAA audio and read multi-track QAAB banks. The Rust library has no third-party dependencies.

```sh
cargo add quaaudio
```

```rust
use quaaudio::{decode_qaa, encode_lossless_qaa, SamplePrecision};

let samples = vec![0_i32; 2048];
let bytes = encode_lossless_qaa(&samples, 2, 48_000, SamplePrecision::Int16, true).unwrap();
let decoded = decode_qaa(&bytes).unwrap();
assert_eq!(decoded.pcm_i32.unwrap(), samples);
```

For long recordings use `QaaStreamDecoder`. To install the command-line encoder, decoder and bank builder, run the following commands in a directory containing a PCM WAV file.

```sh
cargo install quaaudio --locked
quaaudio encode input.wav -o track.qaa --lossless
quaaudio info track.qaa
quaaudio decode track.qaa -o restored.wav
```

[Streaming and banks](https://audio.quaengine.com/docs/en/rust/) · [Cleanroom notes](https://github.com/QuaDevTeam/QuaAudio/blob/main/CLEANROOM.md)
