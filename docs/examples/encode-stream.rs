use std::sync::Arc;
use quaaudio::{
    encode_lossless_qaa, QaaStreamDecoder, QuaAudioError,
    SamplePrecision, SolidBankArchive,
};

pub fn stream_and_mount(pcm: &[i32], bank_bytes: Arc<[u8]>) -> Result<Vec<f32>, QuaAudioError> {
    let qaa = encode_lossless_qaa(pcm, 2, 48_000, SamplePrecision::Int16, true)?;
    let mut stream = QaaStreamDecoder::new(Arc::from(qaa))?;
    stream.seek_to_sample(24_000)?;
    let mut out = vec![0.0f32; 2048];
    stream.read_interleaved_f32(&mut out)?;

    let bank = SolidBankArchive::open(bank_bytes)?;
    let _voice = bank.decode_track("voice/ch01/001.ogg")?;
    Ok(out)
}
