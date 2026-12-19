use quaaudio::{
    build_solid_bank, build_solid_bank_with_level, decode_qaa, encode_lossless_qaa,
    encode_lossless_qaa_with_level, encode_lossy_vbr_qaa, encode_lossy_vbr_qaa_with_level,
    BankTrackInput, CodecMode, CompressionLevel, QaaStreamDecoder, SamplePrecision,
    SolidBankArchive,
};

#[test]
fn pooled_prediction_preserves_exact_samples_and_seek_boundaries() {
    let pcm: Vec<_> = (0..140_000)
        .map(|i| {
            if !(100..139_800).contains(&i) {
                return 0;
            }
            let phase = i as f64 * 220.0 * std::f64::consts::TAU / 48000.0;
            (phase.sin() * 10000.0 + (2.0 * phase).sin() * 5000.0).round() as i32
        })
        .collect();
    let standard = encode_lossless_qaa(&pcm, 1, 48000, SamplePrecision::Int16, true).unwrap();
    assert_eq!(standard[4], 2, "lossless files use the version-2 container");
    let high = encode_lossless_qaa_with_level(
        &pcm,
        1,
        48000,
        SamplePrecision::Int16,
        true,
        CompressionLevel::High,
    )
    .unwrap();
    assert!(high.len() < standard.len());
    let decoded = decode_qaa(&high).unwrap();
    assert_eq!(decoded.pcm_i32.as_ref().unwrap(), &pcm);
    let mut stream = QaaStreamDecoder::new(high.into()).unwrap();
    for start in [0, 16_462, 65_630, 131_166, 139_700, 98] {
        stream.seek_to_sample(start as u64).unwrap();
        let mut block = [0.0; 256];
        assert_eq!(
            stream.read_interleaved_f32(&mut block).unwrap(),
            block.len()
        );
        assert_eq!(block, decoded.pcm_f32[start..start + block.len()]);
    }
}

#[test]
fn offline_vbr_keeps_the_standard_float_bits() {
    let pcm: Vec<_> = (0..140_004)
        .map(|i| (i as f32 * 0.072).sin() * 0.4 + (i as f32 * 1.93).cos() * 0.15)
        .collect();
    for solid in [true, false] {
        let standard =
            encode_lossy_vbr_qaa(&pcm, 2, 48000, SamplePrecision::Int16, 12.0, solid).unwrap();
        let high = encode_lossy_vbr_qaa_with_level(
            &pcm,
            2,
            48000,
            SamplePrecision::Int16,
            12.0,
            solid,
            CompressionLevel::High,
        )
        .unwrap();
        assert!(high.len() <= standard.len());
        // The lossy bitstream is unchanged, so lossy files stay readable by version-1 decoders.
        assert_eq!((standard[4], high[4]), (1, 1));
        let a = decode_qaa(&standard).unwrap();
        let b = decode_qaa(&high).unwrap();
        assert_eq!(a.pcm_f32.len(), b.pcm_f32.len());
        assert!(a
            .pcm_f32
            .iter()
            .zip(&b.pcm_f32)
            .all(|(x, y)| x.to_bits() == y.to_bits()));
    }
}

#[test]
fn bank_shares_only_identical_lossless_tracks_and_keeps_independent_keys() {
    let mut seed = 41u32;
    let mut track = BankTrackInput {
        key: "original".into(),
        channels: 1,
        sample_rate: 48000,
        precision: SamplePrecision::Int16,
        mode: CodecMode::Lossless,
        pcm_i32: (0..72_000)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (seed >> 16) as i32 - 32768
            })
            .collect(),
        pcm_f32: vec![],
    };
    let mut tracks = vec![track.clone()];
    track.key = "copy".into();
    tracks.push(track.clone());
    track.key = "other precision".into();
    track.precision = SamplePrecision::Int24;
    tracks.push(track.clone());
    track.key = "one difference".into();
    track.precision = SamplePrecision::Int16;
    track.pcm_i32[50_000] ^= 1;
    tracks.push(track.clone());
    track.key = "resampled".into();
    track.sample_rate = 44100;
    tracks.push(track.clone());
    track.mode = CodecMode::LossyVbr {
        target_ratio_x100: 1200,
    };
    track.pcm_f32 = vec![0.0; 4800];
    track.key = "silent".into();
    tracks.push(track.clone());
    track.pcm_f32[1000] = 1.0;
    track.key = "click".into();
    tracks.push(track);
    let (single, _) = build_solid_bank(&tracks[..1], 65536).unwrap();
    let (pair, _) = build_solid_bank(&tracks[..2], 65536).unwrap();
    assert!(pair.len() < single.len() + 128);
    let standard = build_solid_bank(&tracks, 65536).unwrap();
    let high = build_solid_bank_with_level(&tracks, 65536, CompressionLevel::High).unwrap();
    assert!(high.0.len() <= standard.0.len());
    for (bytes, metas) in [standard, high] {
        let archive = SolidBankArchive::open(bytes.into()).unwrap();
        assert_eq!(metas.len(), tracks.len());
        for t in &tracks {
            let decoded = archive.decode_track(&t.key).unwrap();
            assert_eq!(decoded.precision, t.precision);
            assert_eq!(decoded.sample_rate, t.sample_rate);
            if t.mode == CodecMode::Lossless {
                assert_eq!(decoded.pcm_i32.as_ref().unwrap(), &t.pcm_i32);
            } else {
                assert_eq!(decoded.pcm_f32.iter().all(|&x| x == 0.0), t.key == "silent");
            }
        }
    }
}
