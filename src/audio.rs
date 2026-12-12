//! Sound output. The core produces stereo samples at its own rate; this
//! plays them on the default output device at whatever rate that device
//! wants, stretching by straight-line interpolation.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct Audio {
    queue: Arc<Mutex<VecDeque<[f32; 2]>>>,
    /// At most this many frames wait in the queue, which bounds the delay.
    limit: usize,
    /// Set by the sound system when this output has ended for good.
    lost: Arc<AtomicBool>,
    _stream: cpal::Stream,
}

/// When to try opening the sound output again: soon at first, then
/// leaving twice as long each time, so that a computer with nothing to
/// play sound on is not asked over and over.
pub struct Retry {
    wait: Duration,
    at: Instant,
}

impl Retry {
    const FIRST: Duration = Duration::from_secs(1);
    const LONGEST: Duration = Duration::from_secs(32);

    pub fn new(now: Instant) -> Retry {
        Retry {
            wait: Retry::FIRST,
            at: now + Retry::FIRST,
        }
    }

    /// True when it is time for a try, which then counts as made.
    pub fn due(&mut self, now: Instant) -> bool {
        if now < self.at {
            return false;
        }
        self.at = now + self.wait;
        self.wait = (self.wait * 2).min(Retry::LONGEST);
        true
    }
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
        let lost = Arc::new(AtomicBool::new(false));
        let (q, l) = (queue.clone(), lost.clone());
        let stream = match format {
            SampleFormat::F32 => build::<f32>(&device, config, core_rate, q, l)?,
            SampleFormat::I16 => build::<i16>(&device, config, core_rate, q, l)?,
            SampleFormat::U16 => build::<u16>(&device, config, core_rate, q, l)?,
            SampleFormat::I32 => build::<i32>(&device, config, core_rate, q, l)?,
            other => anyhow::bail!("sound format {other} is not supported"),
        };
        stream.play()?;
        Ok(Audio {
            queue,
            limit: (core_rate * 0.2) as usize,
            lost,
            _stream: stream,
        })
    }

    /// True once this output has ended for good: the headphones were
    /// pulled out, or the system now plays sound somewhere else. Nothing
    /// more comes out of it, and a new one has to be opened.
    pub fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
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
    lost: Arc<AtomicBool>,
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
        move |err| {
            eprintln!("sound: {err}");
            if ends_the_stream(err.kind()) {
                lost.store(true, Ordering::Relaxed);
            }
        },
        None,
    )?;
    Ok(stream)
}

/// Whether what the sound system reports means the output has ended. On
/// Windows that is how a change of the default device arrives: plugging
/// headphones in ends the stream to the speakers. Systems that move the
/// stream over by themselves say so, and that is no ending.
fn ends_the_stream(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated | ErrorKind::HostUnavailable
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lost_output_is_told_from_one_that_moved_by_itself() {
        assert!(ends_the_stream(ErrorKind::DeviceNotAvailable));
        assert!(ends_the_stream(ErrorKind::StreamInvalidated));
        assert!(!ends_the_stream(ErrorKind::DeviceChanged));
        assert!(!ends_the_stream(ErrorKind::RealtimeDenied));
    }

    #[test]
    fn opening_the_sound_again_is_tried_less_and_less_often() {
        let start = Instant::now();
        let mut retry = Retry::new(start);
        let mut tries = Vec::new();
        // Asked sixty times a second for two minutes, as the game loop does.
        for frame in 0..120 * 60 {
            let now = start + Duration::from_millis(frame * 1000 / 60);
            if retry.due(now) {
                tries.push((now - start).as_secs());
            }
        }
        assert_eq!(tries, [1, 2, 4, 8, 16, 32, 64, 96]);
    }
}
