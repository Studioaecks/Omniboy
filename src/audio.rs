//! Sound output. The core produces stereo samples at its own rate; this
//! plays them on the default output device at whatever rate that device
//! wants, stretching by straight-line interpolation.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct Audio {
    queue: Arc<Mutex<VecDeque<[f32; 2]>>>,
    /// At most this many frames wait in the queue, which bounds the delay.
    limit: usize,
    /// Set by the sound system when this output has ended for good.
    lost: Arc<AtomicBool>,
    /// How loud the samples are played, as the bits of an `f32` from 0 to
    /// 1. The sound system's thread reads it for every stretch it plays.
    loudness: Arc<AtomicU32>,
    /// Samples a second, as the core makes them.
    rate: f64,
    _stream: cpal::Stream,
}

/// The loudest step of Omniboy's own volume. Step 0 is silence.
pub const LOUDEST: u8 = 10;

/// How loud a step of the volume is, from 0 (silent) to 1 (as the game
/// made it). The steps are squared, because the ear hears a halved
/// signal as only a little quieter: this way each step sounds like about
/// the same change.
pub fn loudness(step: u8) -> f32 {
    let part = f32::from(step.min(LOUDEST)) / f32::from(LOUDEST);
    part * part
}

/// The short soft note that lets the player hear a volume they have just
/// set, as samples at `rate` a second. It swells and fades, so that it
/// neither starts nor ends with a click.
pub fn note(rate: f64) -> Vec<[f32; 2]> {
    const SECONDS: f64 = 0.09;
    const PITCH: f64 = 880.0;
    const HEIGHT: f64 = 0.3;
    let count = (rate * SECONDS) as usize;
    (0..count)
        .map(|i| {
            let along = i as f64 / count as f64;
            let swell = (std::f64::consts::PI * along).sin();
            let wave = (std::f64::consts::TAU * PITCH * i as f64 / rate).sin();
            let sample = (HEIGHT * swell * swell * wave) as f32;
            [sample, sample]
        })
        .collect()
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
    /// Opens the system's sound output for a core that makes `core_rate`
    /// samples a second, played `loudness` loud (0 to 1).
    pub fn open(core_rate: f64, loudness: f32) -> anyhow::Result<Audio> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| anyhow::anyhow!("no sound output device"))?;
        let supported = device.default_output_config()?;
        let format = supported.sample_format();
        let config: StreamConfig = supported.into();
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let lost = Arc::new(AtomicBool::new(false));
        let loudness = Arc::new(AtomicU32::new(loudness.to_bits()));
        let heard = Heard {
            queue: queue.clone(),
            lost: lost.clone(),
            loudness: loudness.clone(),
        };
        let stream = match format {
            SampleFormat::F32 => build::<f32>(&device, config, core_rate, heard)?,
            SampleFormat::I16 => build::<i16>(&device, config, core_rate, heard)?,
            SampleFormat::U16 => build::<u16>(&device, config, core_rate, heard)?,
            SampleFormat::I32 => build::<i32>(&device, config, core_rate, heard)?,
            other => anyhow::bail!("sound format {other} is not supported"),
        };
        stream.play()?;
        Ok(Audio {
            queue,
            limit: (core_rate * 0.2) as usize,
            lost,
            loudness,
            rate: core_rate,
            _stream: stream,
        })
    }

    /// Plays everything from now on this loud, from 0 (silent) to 1.
    pub fn set_loudness(&self, loudness: f32) {
        self.loudness.store(loudness.to_bits(), Ordering::Relaxed);
    }

    /// Plays the short note by which a newly set volume is heard, in
    /// place of whatever was waiting.
    pub fn sound_the_note(&self) {
        let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        q.clear();
        q.extend(note(self.rate));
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

/// What the game loop shares with the sound system's thread.
struct Heard {
    queue: Arc<Mutex<VecDeque<[f32; 2]>>>,
    lost: Arc<AtomicBool>,
    loudness: Arc<AtomicU32>,
}

/// Turns the core's samples into the output's: as many a second as the
/// output wants, by straight-line interpolation, and as loud as asked.
struct Stretch {
    /// Core samples for each output sample.
    step: f64,
    position: f64,
    current: [f32; 2],
    next: [f32; 2],
}

impl Stretch {
    fn new(core_rate: f64, output_rate: f64) -> Stretch {
        Stretch {
            step: core_rate / output_rate,
            position: 0.0,
            current: [0.0; 2],
            next: [0.0; 2],
        }
    }

    /// Fills `out`, which holds `channels` samples for each moment, from
    /// the samples waiting in `queue`.
    fn fill<T>(
        &mut self,
        out: &mut [T],
        channels: usize,
        queue: &mut VecDeque<[f32; 2]>,
        loudness: f32,
    ) where
        T: SizedSample + FromSample<f32>,
    {
        for frame in out.chunks_mut(channels) {
            self.position += self.step;
            while self.position >= 1.0 {
                self.position -= 1.0;
                self.current = self.next;
                // With nothing queued, glide to silence instead of
                // repeating the last sample as a hum.
                self.next = queue.pop_front().unwrap_or([0.0, 0.0]);
            }
            let t = self.position as f32;
            let mix = [
                (self.current[0] + (self.next[0] - self.current[0]) * t) * loudness,
                (self.current[1] + (self.next[1] - self.current[1]) * t) * loudness,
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
    }
}

fn build<T>(
    device: &cpal::Device,
    config: StreamConfig,
    core_rate: f64,
    heard: Heard,
) -> anyhow::Result<cpal::Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = config.channels as usize;
    let mut stretch = Stretch::new(core_rate, config.sample_rate as f64);
    let Heard {
        queue,
        lost,
        loudness,
    } = heard;
    let stream = device.build_output_stream(
        config,
        move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
            let loudness = f32::from_bits(loudness.load(Ordering::Relaxed));
            let mut q = queue.lock().unwrap_or_else(|e| e.into_inner());
            stretch.fill(out, channels, &mut q, loudness);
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
    fn the_volume_goes_from_silence_to_the_games_own_loudness() {
        assert_eq!(loudness(0), 0.0);
        assert_eq!(loudness(LOUDEST), 1.0);
        assert_eq!(loudness(200), 1.0);
        // Every step up is louder, and none is a jump of more than a
        // fifth of the whole.
        for step in 0..LOUDEST {
            let (here, above) = (loudness(step), loudness(step + 1));
            assert!(above > here && above - here < 0.2, "step {step}");
        }

        // What comes out is the game's sound times that loudness, on
        // both sides, at the same pitch.
        let wave: Vec<[f32; 2]> = (0..480)
            .map(|i| {
                let at = (i as f32 * 0.1).sin() * 0.8;
                [at, -at]
            })
            .collect();
        let played = |loudness: f32| {
            let mut queue: VecDeque<[f32; 2]> = wave.iter().copied().collect();
            let mut out = vec![0.0f32; 2 * 480];
            Stretch::new(48000.0, 48000.0).fill(&mut out, 2, &mut queue, loudness);
            out
        };
        let (full, half, none) = (played(1.0), played(0.5), played(0.0));
        let peak = |out: &[f32]| out.iter().fold(0.0f32, |most, s| most.max(s.abs()));
        assert!((peak(&full) - 0.8).abs() < 0.01, "{}", peak(&full));
        for (i, (f, h)) in full.iter().zip(&half).enumerate() {
            assert!((f * 0.5 - h).abs() < 1e-6, "sample {i}");
        }
        assert!(none.iter().all(|s| *s == 0.0));
        // Left and right stay apart, and one speaker gets both.
        assert!(full.chunks(2).all(|pair| pair[0] == -pair[1]));
        let mut queue: VecDeque<[f32; 2]> = wave.iter().copied().collect();
        let mut one = vec![0.0f32; 480];
        Stretch::new(48000.0, 48000.0).fill(&mut one, 1, &mut queue, 1.0);
        assert!(one.iter().all(|s| *s == 0.0));

        // Whole numbers, as most sound cards take them.
        let mut queue: VecDeque<[f32; 2]> = wave.iter().copied().collect();
        let mut whole = vec![0i16; 2 * 480];
        Stretch::new(48000.0, 48000.0).fill(&mut whole, 2, &mut queue, 0.25);
        let most = whole.iter().map(|s| s.unsigned_abs()).max().unwrap();
        assert!((6400..6700).contains(&most), "{most}");
    }

    #[test]
    fn the_note_for_a_new_volume_is_short_and_has_no_click() {
        for rate in [32768.0, 44100.0, 48000.0] {
            let note = note(rate);
            // Short enough to wait whole in the queue (a fifth of a
            // second), long enough to be heard.
            let seconds = note.len() as f64 / rate;
            assert!((0.05..0.2).contains(&seconds), "{seconds}");
            // It begins and ends in silence and moves smoothly between.
            assert!(note[0][0].abs() < 0.001 && note[note.len() - 1][0].abs() < 0.001);
            let steepest = note
                .windows(2)
                .map(|pair| (pair[1][0] - pair[0][0]).abs())
                .fold(0.0f32, f32::max);
            assert!(steepest < 0.06, "{steepest}");
            // It can be heard, and is never as loud as a game can be.
            let peak = note.iter().fold(0.0f32, |most, s| most.max(s[0].abs()));
            assert!((0.2..0.35).contains(&peak), "{peak}");
            assert!(note.iter().all(|s| s[0] == s[1]));
        }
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
