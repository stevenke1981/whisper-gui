use anyhow::Context;
use chrono;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::{Arc, Mutex};

const SAMPLE_RATE: u32 = 16000;
const CHANNELS: u16 = 1;
/// Max recording duration in seconds (~10 minutes).
const MAX_RECORDING_SECS: u64 = 600;
/// Maximum sample count before we start dropping samples to prevent OOM.
const MAX_RECORDING_SAMPLES: usize = (SAMPLE_RATE as usize) * (MAX_RECORDING_SECS as usize);

pub struct AudioRecorder {
    stream: Option<cpal::Stream>,
    buffer: Arc<Mutex<Vec<f32>>>,
}

impl AudioRecorder {
    pub fn new() -> Self {
        Self {
            stream: None,
            buffer: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn start_recording(&mut self) -> anyhow::Result<()> {
        let host = cpal::default_host();
        let device = host
            .default_input_device()
            .context("No input device found")?;

        let config = cpal::StreamConfig {
            channels: CHANNELS,
            sample_rate: SAMPLE_RATE,
            buffer_size: cpal::BufferSize::Default,
        };

        let buffer = self.buffer.clone();

        let err_fn = |err| {
            eprintln!("Audio stream error: {}", err);
        };

        let stream = device.build_input_stream(
            &config,
            move |data: &[f32], _: &cpal::InputCallbackInfo| {
                if let Ok(mut buf) = buffer.lock() {
                    // Silently drop data if we exceed max recording length (OOM protection)
                    if buf.len() < MAX_RECORDING_SAMPLES {
                        buf.extend_from_slice(data);
                    }
                }
            },
            err_fn,
            None,
        )?;

        stream.play()?;
        self.stream = Some(stream);
        self.buffer.lock().unwrap_or_else(|e| e.into_inner()).clear();

        Ok(())
    }

    pub fn stop_recording(&mut self) -> Vec<f32> {
        self.stream = None;
        let mut buf = self.buffer.lock().unwrap_or_else(|e| e.into_inner());
        // Use take() to move the Vec out (zero-copy) and replace with empty Vec
        let mut data = std::mem::take(&mut *buf);
        // Cap at max recording duration to prevent OOM from runaway recordings
        if data.len() > MAX_RECORDING_SAMPLES {
            data.truncate(MAX_RECORDING_SAMPLES);
        }
        data
    }

    pub fn is_recording(&self) -> bool {
        self.stream.is_some()
    }
}

/// Multiply every sample by `gain`, clamping to [-1.0, 1.0] to prevent clipping.
pub fn apply_gain(samples: Vec<f32>, gain: f32) -> Vec<f32> {
    samples.into_iter().map(|s| (s * gain).clamp(-1.0, 1.0)).collect()
}

/// Save f32 PCM samples as a 16-bit mono WAV file.
/// Returns the path written, or an error.
pub fn save_wav(samples: &[f32], out_dir: &str) -> anyhow::Result<String> {
    use std::io::Write;

    std::fs::create_dir_all(out_dir)?;

    let timestamp = chrono::Local::now().format("%Y%m%d_%H%M%S");
    let path = format!("{}/recording_{}.wav", out_dir, timestamp);

    // Convert f32 [-1,1] → i16
    let pcm_i16: Vec<i16> = samples
        .iter()
        .map(|&s| (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16)
        .collect();

    let data_len = (pcm_i16.len() * 2) as u32;
    let mut f = std::fs::File::create(&path)?;

    // RIFF header
    f.write_all(b"RIFF")?;
    f.write_all(&(36u32 + data_len).to_le_bytes())?;
    f.write_all(b"WAVE")?;

    // fmt chunk — 16-bit mono PCM at 16 kHz
    f.write_all(b"fmt ")?;
    f.write_all(&16u32.to_le_bytes())?;          // chunk size
    f.write_all(&1u16.to_le_bytes())?;            // PCM
    f.write_all(&1u16.to_le_bytes())?;            // channels
    f.write_all(&SAMPLE_RATE.to_le_bytes())?;     // sample rate
    f.write_all(&(SAMPLE_RATE * 2).to_le_bytes())?; // byte rate
    f.write_all(&2u16.to_le_bytes())?;            // block align
    f.write_all(&16u16.to_le_bytes())?;           // bits per sample

    // data chunk
    f.write_all(b"data")?;
    f.write_all(&data_len.to_le_bytes())?;
    for s in &pcm_i16 {
        f.write_all(&s.to_le_bytes())?;
    }

    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_apply_gain_identity() {
        // gain of 1.0 returns original values unchanged
        let input = vec![0.5, -0.3, 0.0, 0.8, -0.9];
        let output = apply_gain(input.clone(), 1.0);
        assert_eq!(output, input);
    }

    #[test]
    fn test_apply_gain_multiplication() {
        let input = vec![0.5, -0.3, 0.2];
        let output = apply_gain(input, 2.0);
        assert_eq!(output, vec![1.0, -0.6, 0.4]);
    }

    #[test]
    fn test_apply_gain_clamp_positive() {
        // Values above 1.0 after gain get clamped to 1.0
        let input = vec![0.6, 0.9, 1.0];
        let output = apply_gain(input, 2.0);
        assert_eq!(output, vec![1.0, 1.0, 1.0]);
    }

    #[test]
    fn test_apply_gain_clamp_negative() {
        // Values below -1.0 after gain get clamped to -1.0
        let input = vec![-0.6, -0.9, -1.0];
        let output = apply_gain(input, 2.0);
        assert_eq!(output, vec![-1.0, -1.0, -1.0]);
    }

    #[test]
    fn test_apply_gain_boundary_values() {
        // Values exactly at ±0.5 should double to ±1.0 without clamping
        let output = apply_gain(vec![0.5, -0.5], 2.0);
        assert_eq!(output, vec![1.0, -1.0]);
    }

    #[test]
    fn test_apply_gain_zero_gain() {
        // All values become 0.0 with gain=0
        let output = apply_gain(vec![0.5, -0.3, 0.0], 0.0);
        assert_eq!(output, vec![0.0, 0.0, 0.0]);
    }

    #[test]
    fn test_apply_gain_negative_gain_flips_polarity() {
        let output = apply_gain(vec![0.5, -0.3], -1.0);
        assert_eq!(output, vec![-0.5, 0.3]);
    }

    #[test]
    fn test_apply_gain_empty() {
        assert!(apply_gain(vec![], 2.0).is_empty());
    }

    #[test]
    fn test_apply_gain_fractional_gain() {
        let output = apply_gain(vec![0.8, -0.8], 0.5);
        assert_eq!(output, vec![0.4, -0.4]);
    }

    #[test]
    fn test_apply_gain_no_clamp_needed() {
        // Values that stay within [-1, 1] after gain (use exact f32 values)
        let output = apply_gain(vec![0.2, -0.25, 0.1], 1.5);
        // 0.2*1.5=0.3, -0.25*1.5=-0.375, 0.1*1.5=0.15 — all exact in f32
        assert_eq!(output, vec![0.3, -0.375, 0.15]);
    }
}