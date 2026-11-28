//! Sound output. The core produces stereo samples at its own rate; this
//! plays them on the default output device at whatever rate that device
//! wants, stretching by straight-line interpolation.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

pub struct Audio {
    queue: Arc<Mutex<VecDeque<[f32; 2]>>>,
    /// At most this many frames wait in the queue, which bounds the delay.
    limit: usize,
    _stream: cpal::Stream,
}

impl Audio {
    pub fn open(core_rate: f64) -> anyhow::Result<Audio> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| anyhow::anyhow!("no sound output device"))?;
        let supported = device.default_output_config()?;
        let format = supported.sample_format();
        let config: StreamConfig = supported.into();
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let stream = match format {
            SampleFormat::F32 => build::<f32>(&device, config, core_rate, queue.clone())?,
            SampleFormat::I16 => build::<i16>(&device, config, core_rate, queue.clone())?,
            SampleFormat::U16 => build::<u16>(&device, config, core_rate, queue.clone())?,
            SampleFormat::I32 => build::<i32>(&device, config, core_rate, queue.clone())?,
            other => anyhow::bail!("sound format {other} is not supported"),
        };
        stream.play()?;
        Ok(Audio {
            queue,
            limit: (core_rate * 0.2) as usize,
            _stream: stream,
        })
    }

    /// Queues interleaved stereo samples from the core.
    pub fn push(&self, samples: &[i16]) {
        let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        for pair in samples.chunks_exact(2) {
            q.push_back([pair[0] as f32 / 32768.0, pair[1] as f32 / 32768.0]);
        }
        let extra = q.len().saturating_sub(self.limit);
        q.drain(..extra);
    }

    /// Drops everything waiting, for example when the game is paused.
    pub fn clear(&self) {
        self.queue.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

fn build<T>(
    device: &cpal::Device,
    config: StreamConfig,
    core_rate: f64,
    queue: Arc<Mutex<VecDeque<[f32; 2]>>>,
) -> anyhow::Result<cpal::Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = config.channels as usize;
    let step = core_rate / config.sample_rate as f64;
    let mut position = 0.0f64;
    let mut current = [0.0f32; 2];
    let mut next = [0.0f32; 2];
    let stream = device.build_output_stream(
        config,
        move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
            let mut q = queue.lock().unwrap_or_else(|e| e.into_inner());
            for frame in out.chunks_mut(channels) {
                position += step;
                while position >= 1.0 {
                    position -= 1.0;
                    current = next;
                    // With nothing queued, glide to silence instead of
                    // repeating the last sample as a hum.
                    next = q.pop_front().unwrap_or([0.0, 0.0]);
                }
                let t = position as f32;
                let mix = [
                    current[0] + (next[0] - current[0]) * t,
                    current[1] + (next[1] - current[1]) * t,
                ];
                for (i, sample) in frame.iter_mut().enumerate() {
                    *sample = T::from_sample(match (channels, i) {
                        (1, _) => (mix[0] + mix[1]) * 0.5,
                        (_, 0) => mix[0],
                        (_, 1) => mix[1],
                        _ => 0.0,
                    });
                }
            }
        },
        |err| eprintln!("sound: {err}"),
        None,
    )?;
    Ok(stream)
}
