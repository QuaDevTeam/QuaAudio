//! `quaaudio` CLI: Cleanroom QuaAudio encoder, decoder, solid bank builder, and inspector.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use quaaudio::{
    build_solid_bank_with_level, decode_bank_track, decode_qaa, encode_lossless_qaa_with_level,
    encode_lossy_quality_qaa_with_level, encode_lossy_vbr_qaa_with_level, is_qaa, is_qaab,
    list_solid_bank, parse_wav, resample_wav_data, write_wav_exact, BankTrackInput, CodecMode,
    CompressionLevel, QaaHeader, QuaAudioError, SamplePrecision, WavData,
    DEFAULT_SOLID_CHUNK_BUDGET,
};

fn print_usage() {
    eprintln!(
        "QuaAudio Cleanroom Codec & Solid Bank Tool v0.1.0\n\
         Usage:\n  \
           quaaudio encode <input> -o <output.qaa> [--lossless | --lossy] [--ratio <N> | --quality <0..1>] [--sample-rate <HZ>] [--channels <N>] [--high-compression] [--no-solid]\n  \
           quaaudio decode <input.qaa> -o <output.wav>\n  \
           quaaudio bank <dir_or_files...> -o <output.qaab> [--lossless | --lossy] [--ratio <N> | --quality <0..1>] [--sample-rate <HZ>] [--channels <N>] [--high-compression]\n  \
           quaaudio extract <input.qaab> <track_key> -o <output.wav>\n  \
           quaaudio info <input.qaa|input.qaab>"
    );
}

fn load_audio_file(path: &Path) -> Result<WavData, QuaAudioError> {
    let bytes = fs::read(path)?;
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        return parse_wav(&bytes);
    }
    if is_qaa(&bytes) {
        let dec = decode_qaa(&bytes)?;
        // Lossy sources have no exact integers: hand over 16-bit PCM labelled as such.
        let (precision, pcm_i32) = match dec.pcm_i32 {
            Some(ints) => (dec.precision, ints),
            None => (
                SamplePrecision::Int16,
                dec.pcm_f32
                    .iter()
                    .map(|&v| (v.clamp(-1.0, 1.0) * 32767.0).round() as i32)
                    .collect(),
            ),
        };
        return Ok(WavData {
            sample_rate: dec.sample_rate,
            channels: dec.channels,
            precision,
            pcm_i32,
            pcm_f32: dec.pcm_f32,
        });
    }

    // Fallback to system `ffmpeg` to decode source formats (.ogg, .mp3, .flac, .m4a, .aac) to WAV PCM
    let output = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-i",
            path.to_str().unwrap_or(""),
            "-vn",
            "-c:a",
            "pcm_s24le",
            "-f",
            "wav",
            "pipe:1",
        ])
        .output()
        .map_err(|e| {
            QuaAudioError::Unsupported(format!(
                "non-WAV input \"{}\" requires ffmpeg in PATH: {e}",
                path.display()
            ))
        })?;

    if !output.status.success() {
        return Err(QuaAudioError::InvalidFormat(format!(
            "ffmpeg failed decoding \"{}\": {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    parse_wav(&output.stdout)
}

fn collect_audio_files(root: &Path, cur: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = fs::read_dir(cur) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|x| x.path())).collect();
    paths.sort();
    for p in paths {
        if p.is_dir() {
            collect_audio_files(root, &p, out);
        } else if let Some(ext) = p.extension().and_then(|s| s.to_str()) {
            let ext_l = ext.to_ascii_lowercase();
            if matches!(
                ext_l.as_str(),
                "wav" | "ogg" | "mp3" | "flac" | "aac" | "m4a" | "opus" | "qaa"
            ) {
                let rel = p
                    .strip_prefix(root)
                    .unwrap_or(&p)
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((rel, p));
            }
        }
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        print_usage();
        return Ok(());
    }

    let sub = args[0].as_str();
    match sub {
        "encode" => {
            let mut input: Option<PathBuf> = None;
            let mut output: Option<PathBuf> = None;
            let mut lossy = false;
            let mut ratio = 8.0f32;
            let mut quality: Option<f32> = None;
            let mut target_sr: Option<u32> = None;
            let mut target_ch: Option<u8> = None;
            let mut level = CompressionLevel::Standard;
            let mut solid = true;

            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "-o" | "--output" => {
                        i += 1;
                        output = args.get(i).map(PathBuf::from);
                    }
                    "--lossless" => {
                        lossy = false;
                        quality = None;
                    }
                    "--high-compression" => level = CompressionLevel::High,
                    "--lossy" | "--vbr" => lossy = true,
                    "--ratio" | "--target-ratio" => {
                        i += 1;
                        lossy = true;
                        quality = None;
                        ratio = args
                            .get(i)
                            .ok_or("missing value for --ratio")?
                            .parse::<f32>()
                            .map_err(|_| "invalid float for --ratio")?;
                    }
                    "-q" | "--quality" => {
                        i += 1;
                        lossy = true;
                        let q = args
                            .get(i)
                            .ok_or("missing value for --quality")?
                            .parse::<f32>()
                            .map_err(|_| "invalid float for --quality")?;
                        if !(0.0..=1.0).contains(&q) {
                            return Err("--quality must be in [0.0, 1.0]".into());
                        }
                        quality = Some(q);
                    }
                    "-r" | "--sample-rate" => {
                        i += 1;
                        let sr = args
                            .get(i)
                            .ok_or("missing value for --sample-rate")?
                            .parse::<u32>()
                            .map_err(|_| "invalid integer for --sample-rate")?;
                        target_sr = Some(sr);
                    }
                    "-c" | "--channels" => {
                        i += 1;
                        let ch = args
                            .get(i)
                            .ok_or("missing value for --channels")?
                            .parse::<u8>()
                            .map_err(|_| "invalid integer for --channels")?;
                        target_ch = Some(ch);
                    }
                    "--no-solid" => solid = false,
                    s if !s.starts_with('-') && input.is_none() => input = Some(PathBuf::from(s)),
                    other => return Err(format!("unknown argument: {other}")),
                }
                i += 1;
            }

            let in_path = input.ok_or("missing input audio path")?;
            let out_path = output.unwrap_or_else(|| in_path.with_extension("qaa"));
            let loaded = load_audio_file(&in_path).map_err(|e| e.to_string())?;
            let wav =
                resample_wav_data(&loaded, target_sr, target_ch).map_err(|e| e.to_string())?;
            let raw_pcm_bytes = (wav.pcm_f32.len() / wav.channels as usize)
                * (wav.channels as usize)
                * wav.precision.bytes_per_sample();

            let encoded = if let Some(q) = quality {
                encode_lossy_quality_qaa_with_level(
                    &wav.pcm_f32,
                    wav.channels,
                    wav.sample_rate,
                    wav.precision,
                    q,
                    solid,
                    level,
                )
            } else if lossy {
                encode_lossy_vbr_qaa_with_level(
                    &wav.pcm_f32,
                    wav.channels,
                    wav.sample_rate,
                    wav.precision,
                    ratio,
                    solid,
                    level,
                )
            } else {
                encode_lossless_qaa_with_level(
                    &wav.pcm_i32,
                    wav.channels,
                    wav.sample_rate,
                    wav.precision,
                    solid,
                    level,
                )
            }
            .map_err(|e| e.to_string())?;

            if let Some(parent) = out_path.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
            }
            fs::write(&out_path, &encoded).map_err(|e| e.to_string())?;
            let actual_ratio = raw_pcm_bytes as f64 / encoded.len().max(1) as f64;
            println!(
                "Encoded {} -> {} ({}) | PCM {} B -> {} B ({:.2}x compression)",
                in_path.display(),
                out_path.display(),
                if let Some(q) = quality {
                    format!("Lossy Constant-Q {q:.2}")
                } else if lossy {
                    format!("Lossy VBR target {ratio:.2}x")
                } else {
                    "Lossless".to_string()
                },
                raw_pcm_bytes,
                encoded.len(),
                actual_ratio
            );
            Ok(())
        }
        "decode" => {
            let mut input: Option<PathBuf> = None;
            let mut output: Option<PathBuf> = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "-o" | "--output" => {
                        i += 1;
                        output = args.get(i).map(PathBuf::from);
                    }
                    s if !s.starts_with('-') && input.is_none() => input = Some(PathBuf::from(s)),
                    other => return Err(format!("unknown argument: {other}")),
                }
                i += 1;
            }
            let in_path = input.ok_or("missing input .qaa path")?;
            let out_path = output.unwrap_or_else(|| in_path.with_extension("wav"));
            let bytes = fs::read(&in_path).map_err(|e| e.to_string())?;
            let dec = decode_qaa(&bytes).map_err(|e| e.to_string())?;
            let wav_bytes = write_wav_exact(
                dec.sample_rate,
                dec.channels,
                dec.precision,
                dec.pcm_i32.as_deref(),
                &dec.pcm_f32,
            );
            if let Some(parent) = out_path.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
            }
            fs::write(&out_path, wav_bytes).map_err(|e| e.to_string())?;
            println!(
                "Decoded {} -> {} ({} Hz, {} ch, {} samples)",
                in_path.display(),
                out_path.display(),
                dec.sample_rate,
                dec.channels,
                dec.total_samples
            );
            Ok(())
        }
        "bank" => {
            let mut sources: Vec<PathBuf> = Vec::new();
            let mut output: Option<PathBuf> = None;
            let mut lossy = false;
            let mut ratio = 8.0f32;
            let mut quality: Option<f32> = None;
            let mut target_sr: Option<u32> = None;
            let mut target_ch: Option<u8> = None;
            let mut level = CompressionLevel::Standard;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "-o" | "--output" => {
                        i += 1;
                        output = args.get(i).map(PathBuf::from);
                    }
                    "--lossless" => {
                        lossy = false;
                        quality = None;
                    }
                    "--high-compression" => level = CompressionLevel::High,
                    "--lossy" | "--vbr" => lossy = true,
                    "--ratio" | "--target-ratio" => {
                        i += 1;
                        lossy = true;
                        quality = None;
                        ratio = args
                            .get(i)
                            .ok_or("missing value for --ratio")?
                            .parse::<f32>()
                            .map_err(|_| "invalid float for --ratio")?;
                    }
                    "-q" | "--quality" => {
                        i += 1;
                        lossy = true;
                        let q = args
                            .get(i)
                            .ok_or("missing value for --quality")?
                            .parse::<f32>()
                            .map_err(|_| "invalid float for --quality")?;
                        if !(0.0..=1.0).contains(&q) {
                            return Err("--quality must be in [0.0, 1.0]".into());
                        }
                        quality = Some(q);
                    }
                    "-r" | "--sample-rate" => {
                        i += 1;
                        let sr = args
                            .get(i)
                            .ok_or("missing value for --sample-rate")?
                            .parse::<u32>()
                            .map_err(|_| "invalid integer for --sample-rate")?;
                        target_sr = Some(sr);
                    }
                    "-c" | "--channels" => {
                        i += 1;
                        let ch = args
                            .get(i)
                            .ok_or("missing value for --channels")?
                            .parse::<u8>()
                            .map_err(|_| "invalid integer for --channels")?;
                        target_ch = Some(ch);
                    }
                    s if !s.starts_with('-') => sources.push(PathBuf::from(s)),
                    other => return Err(format!("unknown argument: {other}")),
                }
                i += 1;
            }
            if sources.is_empty() {
                return Err("missing source directory or audio files for bank".into());
            }
            let out_path = output.ok_or("missing -o <output.qaab>")?;
            let mut discovered = Vec::new();
            for src in &sources {
                if src.is_dir() {
                    collect_audio_files(src, src, &mut discovered);
                } else {
                    let key = src
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| src.to_string_lossy().to_string());
                    discovered.push((key, src.clone()));
                }
            }
            if discovered.is_empty() {
                return Err("no audio files found to build bank".into());
            }

            let mode = if let Some(q) = quality {
                CodecMode::LossyQuality {
                    quality_x1000: (q.clamp(0.0, 1.0) * 1000.0).round() as u16,
                }
            } else if lossy {
                CodecMode::LossyVbr {
                    target_ratio_x100: (ratio * 100.0).round() as u32,
                }
            } else {
                CodecMode::Lossless
            };

            let mut inputs = Vec::with_capacity(discovered.len());
            let mut total_pcm_bytes = 0usize;
            for (key, path) in discovered {
                let loaded = load_audio_file(&path).map_err(|e| format!("{key}: {e}"))?;
                let wav = resample_wav_data(&loaded, target_sr, target_ch)
                    .map_err(|e| format!("{key}: {e}"))?;
                total_pcm_bytes += (wav.pcm_f32.len() / wav.channels as usize)
                    * (wav.channels as usize)
                    * wav.precision.bytes_per_sample();
                inputs.push(BankTrackInput {
                    key,
                    sample_rate: wav.sample_rate,
                    channels: wav.channels,
                    precision: wav.precision,
                    mode,
                    pcm_i32: wav.pcm_i32,
                    pcm_f32: wav.pcm_f32,
                });
            }

            let (bank_bytes, metas) =
                build_solid_bank_with_level(&inputs, DEFAULT_SOLID_CHUNK_BUDGET, level)
                    .map_err(|e| e.to_string())?;
            if let Some(parent) = out_path.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
            }
            fs::write(&out_path, &bank_bytes).map_err(|e| e.to_string())?;
            println!(
                "Built solid bank {} ({} tracks) | PCM {} B -> {} B ({:.2}x solid compression)",
                out_path.display(),
                metas.len(),
                total_pcm_bytes,
                bank_bytes.len(),
                total_pcm_bytes as f64 / bank_bytes.len().max(1) as f64
            );
            Ok(())
        }
        "extract" => {
            if args.len() < 3 {
                return Err("usage: quaaudio extract <bank.qaab> <track_key> -o <out.wav>".into());
            }
            let bank_path = PathBuf::from(&args[1]);
            let key = &args[2];
            let mut output: Option<PathBuf> = None;
            let mut i = 3;
            while i < args.len() {
                match args[i].as_str() {
                    "-o" | "--output" => {
                        i += 1;
                        output = args.get(i).map(PathBuf::from);
                    }
                    other => return Err(format!("unknown argument: {other}")),
                }
                i += 1;
            }
            let out_path = output.ok_or("missing -o <output.wav>")?;
            let bank_bytes = fs::read(&bank_path).map_err(|e| e.to_string())?;
            let dec = decode_bank_track(&bank_bytes, key).map_err(|e| e.to_string())?;
            let wav_bytes = write_wav_exact(
                dec.sample_rate,
                dec.channels,
                dec.precision,
                dec.pcm_i32.as_deref(),
                &dec.pcm_f32,
            );
            fs::write(&out_path, wav_bytes).map_err(|e| e.to_string())?;
            println!("Extracted \"{key}\" -> {}", out_path.display());
            Ok(())
        }
        "info" => {
            let path = args.get(1).ok_or("missing file path for info")?;
            let bytes = fs::read(path).map_err(|e| e.to_string())?;
            if is_qaa(&bytes) {
                let h = QaaHeader::decode(&bytes).map_err(|e| e.to_string())?;
                println!(
                    "Format: QAA1 v{} ({:?})\nChannels: {}\nSample Rate: {} Hz\nPrecision: {:?}\nSamples: {} ({:.3}s, elided silence: {} lead + {} trail)\nSolid Clusters: {}\nEncoded Size: {} bytes",
                    h.version,
                    h.mode,
                    h.channels,
                    h.sample_rate,
                    h.precision,
                    h.total_samples,
                    h.duration_seconds(),
                    h.leading_silent_samples,
                    h.trailing_silent_samples,
                    h.solid_clusters,
                    bytes.len()
                );
            } else if is_qaab(&bytes) {
                let tracks = list_solid_bank(&bytes).map_err(|e| e.to_string())?;
                println!(
                    "Format: QAAB Solid Audio Bank ({} bytes, {} tracks):",
                    bytes.len(),
                    tracks.len()
                );
                for t in tracks {
                    println!(
                        "  - {} | {:?} | {} Hz | {} ch | {} samples (chunk #{})",
                        t.key, t.mode, t.sample_rate, t.channels, t.total_samples, t.solid_chunk_id
                    );
                }
            } else {
                return Err("unrecognized file magic (expected QAA1 or QAAB)".into());
            }
            Ok(())
        }
        other => Err(format!("unknown subcommand: {other}")),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}
