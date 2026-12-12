use anyhow::Context;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// Target sample rate for Whisper — 16 kHz.
const TARGET_SAMPLE_RATE: u32 = 16000;

/// Decode any common audio file to 16 kHz mono f32 PCM samples.
///
/// Supports WAV, MP3, M4A, FLAC, OGG, and OPUS via the symphonia library.
/// Automatically converts multi-channel audio to mono and resamples to 16 kHz.
///
/// # Errors
///
/// Returns an error if the file cannot be opened, the format is unsupported,
/// no audio track is found, or no samples could be decoded.
pub fn decode_audio_file(path: &str) -> anyhow::Result<Vec<f32>> {
    let path = std::path::Path::new(path);
    anyhow::ensure!(path.exists(), "File not found: {}", path.display());

    let file =
        std::fs::File::open(path).with_context(|| format!("Failed to open: {}", path.display()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());

    // Hint the format from the file extension so symphonia can narrow down the probe.
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .context("Failed to probe audio format")?;

    let mut format = probed.format;

    // Find the first audio track that has a known (decodable) codec.
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != symphonia::core::codecs::CODEC_TYPE_NULL)
        .context("No audio track found")?;

    let track_id = track.id;
    let codec_params = track.codec_params.clone();

    let src_sample_rate = codec_params.sample_rate.unwrap_or(44100) as f64;
    let num_channels = codec_params
        .channels
        .map(|c| c.count() as usize)
        .unwrap_or(1);

    let mut decoder = symphonia::default::get_codecs()
        .make(&codec_params, &DecoderOptions::default())
        .context("Failed to create audio decoder — unsupported codec")?;

    // Accumulate interleaved f32 samples across all decoded packets.
    let mut all_samples: Vec<f32> = Vec::new();

    loop {
        let packet = match format.next_packet() {
            Ok(pkt) => pkt,
            Err(symphonia::core::errors::Error::IoError(ref e))
                if e.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break; // normal end of stream
            }
            Err(symphonia::core::errors::Error::IoError(ref e))
                if e.kind() == std::io::ErrorKind::BrokenPipe =>
            {
                break;
            }
            Err(_) => break,
        };

        if packet.track_id() != track_id {
            continue;
        }

        match decoder.decode(&packet) {
            Ok(audio_buf) => {
                let n_frames = audio_buf.frames();
                let spec = *audio_buf.spec();
                let mut sample_buf =
                    SampleBuffer::<f32>::new(n_frames as u64 * spec.channels.count() as u64, spec);
                sample_buf.copy_interleaved_ref(audio_buf);
                all_samples.extend_from_slice(sample_buf.samples());
            }
            Err(symphonia::core::errors::Error::DecodeError(_)) => {
                // Skip corrupt / un-decodable packets.
                continue;
            }
            Err(e) => {
                // Non-fatal: log and stop decoding.
                eprintln!("Audio decode warning: {}", e);
                break;
            }
        }
    }

    anyhow::ensure!(
        !all_samples.is_empty(),
        "No audio samples could be decoded"
    );

    // Downmix multi-channel audio to mono by averaging channel samples.
    let mono: Vec<f32> = if num_channels > 1 {
        all_samples
            .chunks(num_channels)
            .map(|chunk| {
                let sum: f32 = chunk.iter().sum();
                sum / chunk.len() as f32
            })
            .collect()
    } else {
        all_samples
    };

    // Resample to 16 kHz if the source rate differs.
    let target = TARGET_SAMPLE_RATE as f64;
    if (src_sample_rate - target).abs() > 1.0 {
        Ok(resample_linear(&mono, src_sample_rate, target))
    } else {
        Ok(mono)
    }
}

/// Simple linear-interpolation resampler for mono f32 audio.
///
/// Converts `samples` from `from_hz` to `to_hz` using linear interpolation.
/// This is a basic SRC — sufficient for speech-to-text quality.
fn resample_linear(samples: &[f32], from_hz: f64, to_hz: f64) -> Vec<f32> {
    if samples.is_empty() {
        return Vec::new();
    }

    let ratio = from_hz / to_hz;
    let out_len = (samples.len() as f64 / ratio).ceil() as usize;
    let mut out = Vec::with_capacity(out_len);

    for i in 0..out_len {
        let src_pos = i as f64 * ratio;
        let idx = src_pos as usize;
        let frac = src_pos - idx as f64;

        if idx + 1 < samples.len() {
            // Linear interpolation between two adjacent samples.
            out.push(samples[idx] + frac as f32 * (samples[idx + 1] - samples[idx]));
        } else {
            // Last sample — no neighbour to interpolate with.
            out.push(samples[idx]);
        }
    }

    out
}
