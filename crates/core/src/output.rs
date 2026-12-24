//! cpal output, DSP chain and FFT tap.
//!
//! [`PlayerOutput`] owns a `cpal` output stream whose callback pulls
//! stereo-interleaved `f32` samples from an [`AudioSource`] ring buffer,
//! resamples them when the file's native rate differs from the device
//! rate (linear interpolation, see [`LinearResampler`]), runs the DSP
//! chain (equalizer, then linear volume), taps the processed samples
//! into an FFT analyser, and writes the result to the device.
//! Underrun — no source, a paused/empty source, or a poisoned lock —
//! produces silence, never a panic.
//!
//! The DSP state (equalizer + volume) and the latest spectrum live in
//! `Arc<Mutex<…>>` shared with the callback thread, so `set_eq`,
//! `set_volume` and `spectrum_snapshot` can be called from any thread
//! while the stream runs. The spectrum snapshot is only replaced when
//! a new FFT window completes; between windows the previous snapshot
//! is returned unchanged.
//!
//! [`AudioSource`] is shared as `Arc<Mutex<Option<Arc<Mutex<AudioSource>>>>>`: the
//! callback needs `&mut` access to `read_samples`, which a borrowed
//! reference cannot provide to a `'static` cpal callback. Callers keep
//! their own clone of the shared handle (see
//! [`PlayerOutput::audio_source`]) to drive `play`/`pause`/`seek`.

use std::collections::VecDeque;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, Device, SampleFormat, Stream, StreamConfig};
use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

use crate::audio::AudioSource;
use crate::equalizer::Equalizer;
use crate::spectrum::aggregate_bars;

/// FFT window length, in mono samples.
pub const FFT_SIZE: usize = 2048;
/// Number of magnitude bins returned by [`PlayerOutput::spectrum_snapshot`]:
/// the first half of a [`FFT_SIZE`]-point FFT (bins `0..1024`).
pub const SPECTRUM_BINS: usize = 1024;

/// Shared, replaceable `AudioSource` handle: the outer mutex guards
/// which source is attached, the inner one guards the source itself.
type SharedSource = Arc<Mutex<Option<Arc<Mutex<AudioSource>>>>>;

/// Builds an [`Equalizer`] at `sample_rate` with `gains_db` applied.
fn equalizer_at_rate(gains_db: [f32; 10], sample_rate: u32) -> Equalizer {
    let mut equalizer = Equalizer::new(sample_rate);
    for (band, &gain) in gains_db.iter().enumerate() {
        equalizer.set_gain(band, gain);
    }
    equalizer
}

/// Peak limiter for stereo-interleaved samples: boosted EQ bands may play
/// louder, but never beyond full scale, where the device would clip.
///
/// The gain drops at once when a frame would exceed `1.0` and recovers
/// smoothly; both channels share it, so the stereo image stays put.
/// Signals within full scale pass unchanged.
struct Limiter {
    gain: f32,
    /// Share of the gain reduction left after one frame.
    release: f32,
}

impl Limiter {
    const RELEASE_SECS: f32 = 0.2;

    fn new(sample_rate: u32) -> Limiter {
        Limiter {
            gain: 1.0,
            release: (-1.0 / (Self::RELEASE_SECS * sample_rate.max(1) as f32)).exp(),
        }
    }

    fn process(&mut self, samples: &mut [f32]) {
        for frame in samples.chunks_mut(2) {
            self.gain = 1.0 - (1.0 - self.gain) * self.release;
            let peak = frame.iter().fold(0.0_f32, |peak, s| peak.max(s.abs()));
            if peak * self.gain > 1.0 {
                self.gain = 1.0 / peak;
            }
            for sample in frame {
                *sample *= self.gain;
            }
        }
    }
}

/// DSP state shared between the owner thread and the cpal callback.
struct DspState {
    equalizer: Equalizer,
    limiter: Limiter,
    volume: f32,
}

impl DspState {
    fn new(sample_rate: u32) -> DspState {
        DspState {
            equalizer: Equalizer::new(sample_rate),
            limiter: Limiter::new(sample_rate),
            volume: 1.0,
        }
    }

    fn set_volume(&mut self, volume: f32) {
        self.volume = clamp_volume(volume);
    }

    /// Takes over the gains of `eq` at this DSP state's sample rate (the
    /// device rate). Only changed bands are touched and the filters keep
    /// their state, so dragging a slider does not click.
    fn set_eq(&mut self, eq: &Equalizer) {
        for (band, &gain) in eq.gains_db.iter().enumerate() {
            if self.equalizer.gains_db[band] != gain {
                self.equalizer.set_gain(band, gain);
            }
        }
    }

    /// Rebuilds the equalizer at `sample_rate`, preserving its gains
    /// and the current volume. Used when `start` falls back to a
    /// device config whose rate differs from the requested one, so
    /// band centre frequencies are computed for the actual rate.
    fn retune(&mut self, sample_rate: u32) {
        if sample_rate == 0 {
            return;
        }
        self.equalizer = equalizer_at_rate(self.equalizer.gains_db, sample_rate);
        self.limiter = Limiter::new(sample_rate);
    }

    /// Equalizer, linear volume, then the limiter, in place.
    fn process(&mut self, samples: &mut [f32]) {
        self.equalizer.process(samples);
        let volume = self.volume;
        for sample in samples.iter_mut() {
            *sample *= volume;
        }
        self.limiter.process(samples);
    }
}

/// Clamps a volume request to `0.0..=1.0`; non-finite values become `0.0`.
fn clamp_volume(volume: f32) -> f32 {
    if !volume.is_finite() {
        0.0
    } else {
        volume.clamp(0.0, 1.0)
    }
}

/// Runs `samples` through `dsp` and feeds their mono mix to `analyzer`.
/// Returns the new spectrum when the FFT window completed during this
/// call, otherwise `None`.
fn process_and_tap(
    samples: &mut [f32],
    dsp: &mut DspState,
    analyzer: &mut SpectrumAnalyzer,
) -> Option<Vec<f32>> {
    dsp.process(samples);
    let mut mono = Vec::with_capacity(samples.len() / 2 + 1);
    for chunk in samples.as_chunks::<2>().0 {
        mono.push((chunk[0] + chunk[1]) * 0.5);
    }
    if samples.len() % 2 == 1 {
        mono.push(samples[samples.len() - 1]);
    }
    analyzer.push_samples(&mono)
}

/// Hann-windowed FFT analyser over mono samples.
///
/// Collects [`FFT_SIZE`] samples, then computes a forward FFT and
/// returns the first [`SPECTRUM_BINS`] magnitudes normalized so that a
/// full-scale sine peaks at about `1.0` (Hann coherent gain is `0.5`,
/// so the FFT peak of an amplitude-`A` sine is `A * FFT_SIZE / 4`).
/// Values are clamped to `0.0..=1.0`.
struct SpectrumAnalyzer {
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    buffer: Vec<Complex<f32>>,
}

impl SpectrumAnalyzer {
    fn new() -> SpectrumAnalyzer {
        let mut planner = FftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(FFT_SIZE);
        let window = (0..FFT_SIZE)
            .map(|index| {
                0.5 * (1.0
                    - (2.0 * std::f32::consts::PI * index as f32 / (FFT_SIZE - 1) as f32).cos())
            })
            .collect();
        SpectrumAnalyzer {
            fft,
            window,
            buffer: Vec::with_capacity(FFT_SIZE),
        }
    }

    /// Feeds one mono sample; returns a new spectrum when the window
    /// completes, otherwise `None`.
    fn push_mono(&mut self, sample: f32) -> Option<Vec<f32>> {
        self.buffer.push(Complex::new(sample, 0.0));
        if self.buffer.len() < FFT_SIZE {
            return None;
        }
        Some(self.compute())
    }

    /// Feeds mono samples; returns the spectrum of the most recent
    /// completed window, if any completed during this call.
    fn push_samples(&mut self, samples: &[f32]) -> Option<Vec<f32>> {
        let mut latest = None;
        for &sample in samples {
            if let Some(spectrum) = self.push_mono(sample) {
                latest = Some(spectrum);
            }
        }
        latest
    }

    fn compute(&mut self) -> Vec<f32> {
        for (index, sample) in self.buffer.iter_mut().enumerate() {
            sample.re *= self.window[index];
        }
        self.fft.process(&mut self.buffer);
        let scale = FFT_SIZE as f32 / 4.0;
        let spectrum: Vec<f32> = self
            .buffer
            .iter()
            .take(SPECTRUM_BINS)
            .map(|sample| {
                ((sample.re * sample.re + sample.im * sample.im).sqrt() / scale).clamp(0.0, 1.0)
            })
            .collect();
        self.buffer.clear();
        spectrum
    }
}

/// Stateful linear-interpolation resampler for stereo-interleaved `f32`.
///
/// The last input frame is always retained so interpolation across
/// `push` boundaries uses the true neighbouring frame; `drain` may
/// therefore return slightly fewer frames than requested on the first
/// call after a `push`. Callers should bypass the resampler when the
/// rates are equal.
struct LinearResampler {
    source_rate: u32,
    target_rate: u32,
    ratio: f32,
    frames: VecDeque<[f32; 2]>,
    /// Fractional position into `frames`; `frames[0]` is the floor frame.
    position: f32,
}

impl LinearResampler {
    fn new(source_rate: u32, target_rate: u32) -> LinearResampler {
        let ratio = if target_rate == 0 {
            1.0
        } else {
            source_rate as f32 / target_rate as f32
        };
        LinearResampler {
            source_rate,
            target_rate,
            ratio,
            frames: VecDeque::new(),
            position: 0.0,
        }
    }

    fn push(&mut self, input: &[f32]) {
        for chunk in input.as_chunks::<2>().0 {
            self.frames.push_back([chunk[0], chunk[1]]);
        }
    }

    /// Source frames that must be pushed so that `drain` can produce
    /// `output_frames`. Counts what is already queued, so nothing piles
    /// up from one callback to the next.
    fn missing_frames(&self, output_frames: usize) -> usize {
        let last = f64::from(self.position)
            + output_frames.saturating_sub(1) as f64 * f64::from(self.ratio);
        // Two neighbours for the last output frame, plus one for rounding.
        (last as usize + 3).saturating_sub(self.frames.len())
    }

    /// Produces up to `max_frames` interpolated stereo frames.
    fn drain(&mut self, max_frames: usize) -> Vec<f32> {
        let mut output = Vec::with_capacity(max_frames * 2);
        while output.len() / 2 < max_frames
            && self.frames.len() >= 2
            && self.position + 1.0 < self.frames.len() as f32
        {
            let floor = self.position.floor() as usize;
            let fraction = self.position - floor as f32;
            let first = self.frames[floor];
            let second = self.frames[floor + 1];
            output.push(first[0] * (1.0 - fraction) + second[0] * fraction);
            output.push(first[1] * (1.0 - fraction) + second[1] * fraction);
            self.position += self.ratio;
            while self.position >= 1.0 {
                self.frames.pop_front();
                self.position -= 1.0;
            }
        }
        output
    }
}

/// Converts stereo-interleaved samples to `device_channels`-interleaved
/// output. Mono mixes the channels, extra channels beyond stereo are
/// silence; frames missing from `stereo` leave the pre-zeroed output
/// silent.
fn convert_channels(stereo: &[f32], device_channels: u16, output: &mut [f32]) {
    let channels = device_channels as usize;
    if channels == 0 {
        return;
    }
    for frame in 0..output.len() / channels {
        let pair = stereo.get(frame * 2..frame * 2 + 2);
        let (left, right) = pair.map_or((0.0, 0.0), |pair| (pair[0], pair[1]));
        for channel in 0..channels {
            output[frame * channels + channel] = match channels {
                1 => (left + right) * 0.5,
                _ => match channel {
                    0 => left,
                    1 => right,
                    _ => 0.0,
                },
            };
        }
    }
}

/// Callback-side state. Owned by the cpal callback closure (via
/// `Arc<Mutex<…>>` so the device rate can be corrected if `start`
/// falls back to the device's default config).
struct OutputProcessor {
    source: SharedSource,
    dsp: Arc<Mutex<DspState>>,
    snapshot: Arc<Mutex<Vec<f32>>>,
    device_sample_rate: u32,
    device_channels: u16,
    resampler: Option<LinearResampler>,
    analyzer: SpectrumAnalyzer,
    /// Whether the FFT runs; shared with [`PlayerOutput`].
    spectrum_enabled: Arc<AtomicBool>,
}

impl OutputProcessor {
    fn new(
        device_sample_rate: u32,
        device_channels: u16,
        source: SharedSource,
        dsp: Arc<Mutex<DspState>>,
        snapshot: Arc<Mutex<Vec<f32>>>,
    ) -> OutputProcessor {
        OutputProcessor {
            source,
            dsp,
            snapshot,
            device_sample_rate,
            device_channels,
            resampler: None,
            analyzer: SpectrumAnalyzer::new(),
            spectrum_enabled: Arc::new(AtomicBool::new(true)),
        }
    }

    fn set_device_format(&mut self, sample_rate: u32, channels: u16) {
        self.device_sample_rate = sample_rate;
        self.device_channels = channels;
        self.resampler = None;
    }

    /// Fills `output` from the source through the DSP chain. Underrun
    /// (no source, no data, poisoned lock) leaves the pre-zeroed
    /// output silent.
    fn render(&mut self, output: &mut [f32]) {
        output.fill(0.0);
        if output.is_empty() || self.device_channels == 0 || self.device_sample_rate == 0 {
            return;
        }
        let output_frames = output.len() / self.device_channels as usize;
        if output_frames == 0 {
            return;
        }

        // Pull from the ring buffer. A source rate of 0 means no
        // track is loaded; treat it like an empty buffer.
        let read = {
            let Ok(slot) = self.source.lock() else {
                return;
            };
            let Some(source) = slot.as_ref() else {
                return;
            };
            let Ok(mut source) = source.lock() else {
                return;
            };
            let source_rate = source.sample_rate();
            if source_rate == 0 {
                return;
            }
            if source_rate == self.device_sample_rate {
                // Drop leftovers, so they cannot leak into a later track.
                self.resampler = None;
            } else if self.resampler.as_ref().is_none_or(|resampler| {
                resampler.source_rate != source_rate
                    || resampler.target_rate != self.device_sample_rate
            }) {
                self.resampler = Some(LinearResampler::new(source_rate, self.device_sample_rate));
            }
            let needed_frames = self.resampler.as_ref().map_or(output_frames, |resampler| {
                resampler.missing_frames(output_frames)
            });
            let mut samples = vec![0.0_f32; needed_frames * 2];
            let read = source.read_samples(&mut samples) & !1;
            samples.truncate(read);
            samples
        };

        let stereo = match self.resampler.as_mut() {
            None => read,
            Some(resampler) => {
                resampler.push(&read);
                resampler.drain(output_frames)
            }
        };
        if stereo.is_empty() {
            return;
        }

        let mut processed = stereo;
        let spectrum = {
            let Ok(mut dsp) = self.dsp.lock() else {
                return;
            };
            if self.spectrum_enabled.load(Ordering::Relaxed) {
                process_and_tap(&mut processed, &mut dsp, &mut self.analyzer)
            } else {
                dsp.process(&mut processed);
                None
            }
        };
        if let Some(spectrum) = spectrum {
            if let Ok(mut snapshot) = self.snapshot.lock() {
                *snapshot = spectrum;
            }
        }
        convert_channels(&processed, self.device_channels, output);
    }
}

fn to_io_error(error: cpal::Error) -> io::Error {
    io::Error::other(error.to_string())
}

/// Builds a Float32 output stream for `device` whose callback renders
/// through `processor`. The returned stream is stopped; call
/// `StreamTrait::play` on it.
fn build_stream(
    device: &Device,
    config: &StreamConfig,
    processor: Arc<Mutex<OutputProcessor>>,
    failed: Arc<AtomicBool>,
) -> Result<Stream, cpal::Error> {
    device.build_output_stream::<f32, _, _>(
        *config,
        move |output: &mut [f32], _info| {
            if let Ok(mut processor) = processor.lock() {
                processor.render(output);
            } else {
                output.fill(0.0);
            }
        },
        move |error| {
            eprintln!("mp3_player: cpal stream error: {error}");
            if matches!(
                error.kind(),
                cpal::ErrorKind::StreamInvalidated | cpal::ErrorKind::DeviceNotAvailable
            ) {
                failed.store(true, Ordering::SeqCst);
            }
        },
        None,
    )
}

/// A running (or, for tests, stream-less) cpal output with DSP chain
/// and FFT tap. Keeping it alive keeps the stream playing; dropping
/// it stops the stream.
pub struct PlayerOutput {
    /// Dropping the stream stops playback; `None` after a failed rebuild.
    stream: Option<Stream>,
    processor: Arc<Mutex<OutputProcessor>>,
    /// Set by the stream's error callback when it needs a rebuild.
    failed: Arc<AtomicBool>,
    suspended: bool,
    spectrum_enabled: Arc<AtomicBool>,
    /// Sample rate and channels asked for at start, preferred on rebuild.
    requested: (u32, u16),
    dsp: Arc<Mutex<DspState>>,
    snapshot: Arc<Mutex<Vec<f32>>>,
    source: SharedSource,
    sample_rate: u32,
    channels: u16,
}

/// Read access to the latest FFT spectrum, independent of the thread that
/// owns the [`PlayerOutput`].
#[derive(Clone, Default)]
pub struct SpectrumHandle(Arc<Mutex<Vec<f32>>>);

impl SpectrumHandle {
    /// The spectrum as `bars` visualizer bars, see
    /// [`crate::spectrum::aggregate_bars`].
    pub fn bars(&self, bars: usize) -> Vec<f32> {
        match self.0.lock() {
            Ok(snapshot) => aggregate_bars(&snapshot, bars),
            Err(_) => vec![0.0; bars],
        }
    }
}

impl PlayerOutput {
    /// Starts a Float32-interleaved output stream at `sample_rate` Hz
    /// with `channels` channels on the default output device, with no
    /// source attached (silence until [`PlayerOutput::set_source`]).
    /// If the device does not support the requested format, falls back
    /// to its default Float32 config; other build errors are returned
    /// as `io::Error`.
    pub fn start(sample_rate: u32, channels: u16) -> io::Result<PlayerOutput> {
        Self::start_shared(sample_rate, channels, Arc::new(Mutex::new(None)))
    }

    /// Like [`PlayerOutput::start`], but with an already-created
    /// shared `AudioSource` handle attached, so the caller keeps a
    /// handle to drive `play`/`pause`/`seek` while the callback reads
    /// from the same ring buffer.
    pub fn start_with_source(
        source: Arc<Mutex<AudioSource>>,
        sample_rate: u32,
        channels: u16,
    ) -> io::Result<PlayerOutput> {
        Self::start_shared(sample_rate, channels, Arc::new(Mutex::new(Some(source))))
    }

    fn start_shared(
        sample_rate: u32,
        channels: u16,
        source: SharedSource,
    ) -> io::Result<PlayerOutput> {
        if sample_rate == 0 || channels == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "sample rate and channel count must be non-zero",
            ));
        }
        let mut output = PlayerOutput::closed(sample_rate, channels, source);
        output.rebuild()?;
        Ok(output)
    }

    /// An output without a stream; [`PlayerOutput::rebuild`] opens it.
    pub fn deferred(sample_rate: u32, channels: u16) -> PlayerOutput {
        PlayerOutput::closed(sample_rate, channels, Arc::new(Mutex::new(None)))
    }

    /// An output without a stream.
    fn closed(sample_rate: u32, channels: u16, source: SharedSource) -> PlayerOutput {
        let dsp = Arc::new(Mutex::new(DspState::new(sample_rate)));
        let snapshot = Arc::new(Mutex::new(vec![0.0_f32; SPECTRUM_BINS]));
        let processor = OutputProcessor::new(
            sample_rate,
            channels,
            Arc::clone(&source),
            Arc::clone(&dsp),
            Arc::clone(&snapshot),
        );
        PlayerOutput {
            stream: None,
            spectrum_enabled: Arc::clone(&processor.spectrum_enabled),
            processor: Arc::new(Mutex::new(processor)),
            failed: Arc::new(AtomicBool::new(false)),
            suspended: false,
            requested: (sample_rate, channels),
            dsp,
            snapshot,
            source,
            sample_rate,
            channels,
        }
    }

    /// Opens a new stream on the current default device, replacing the old
    /// one. Source, volume and equalizer carry over.
    pub fn rebuild(&mut self) -> io::Result<()> {
        // Close the old stream first; its late errors must not count
        // against the new one.
        self.stream = None;
        self.failed = Arc::new(AtomicBool::new(false));
        let device = cpal::default_host()
            .default_output_device()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no default output device"))?;

        let (sample_rate, channels) = self.requested;
        let requested = StreamConfig {
            channels,
            sample_rate,
            buffer_size: BufferSize::Default,
        };
        let stream = match self.open(&device, &requested) {
            Err(error) if error.kind() == cpal::ErrorKind::UnsupportedConfig => {
                let default = device.default_output_config().map_err(to_io_error)?;
                if default.sample_format() != SampleFormat::F32 {
                    return Err(io::Error::new(
                        io::ErrorKind::Unsupported,
                        "default output config is not Float32",
                    ));
                }
                self.open(&device, &default.config())
            }
            result => result,
        }
        .map_err(to_io_error)?;
        stream.play().map_err(to_io_error)?;
        self.stream = Some(stream);
        self.suspended = false;
        Ok(())
    }

    /// Builds a stopped stream for `config` and adapts the DSP to it.
    fn open(&mut self, device: &Device, config: &StreamConfig) -> Result<Stream, cpal::Error> {
        self.sample_rate = config.sample_rate;
        self.channels = config.channels;
        if let Ok(mut processor) = self.processor.lock() {
            processor.set_device_format(config.sample_rate, config.channels);
        }
        if let Ok(mut dsp) = self.dsp.lock() {
            if dsp.equalizer.sample_rate != config.sample_rate {
                dsp.retune(config.sample_rate);
            }
        }
        build_stream(
            device,
            config,
            Arc::clone(&self.processor),
            Arc::clone(&self.failed),
        )
    }

    /// Whether the stream was lost and needs [`PlayerOutput::rebuild`].
    /// Consumes the flag.
    pub fn take_failure(&self) -> bool {
        self.failed.swap(false, Ordering::SeqCst)
    }

    /// Stops the stream to save power until [`PlayerOutput::wake`].
    pub fn suspend(&mut self) {
        if let Some(stream) = &self.stream {
            self.suspended = stream.pause().is_ok();
        }
    }

    /// Restarts a suspended stream. If that fails, the output counts as
    /// lost, see [`PlayerOutput::take_failure`].
    pub fn wake(&mut self) {
        if !std::mem::take(&mut self.suspended) {
            return;
        }
        if let Some(stream) = &self.stream {
            if stream.play().is_err() {
                self.failed.store(true, Ordering::SeqCst);
            }
        }
    }

    /// Attaches a source owned solely by the output. Prefer
    /// [`PlayerOutput::audio_source`] when the caller also needs to
    /// drive playback.
    pub fn set_source(&self, source: AudioSource) {
        if let Ok(mut slot) = self.source.lock() {
            *slot = Some(Arc::new(Mutex::new(source)));
        }
    }

    /// Attaches a shared source handle, replacing any previous source.
    pub fn set_source_shared(&self, source: Arc<Mutex<AudioSource>>) {
        if let Ok(mut slot) = self.source.lock() {
            *slot = Some(source);
        }
    }

    /// Returns the shared `AudioSource` handle attached to this
    /// output, creating (and attaching) a stopped one if none is set.
    /// The callback and the caller share the same ring buffer through
    /// this handle.
    pub fn audio_source(&self) -> Arc<Mutex<AudioSource>> {
        if let Ok(slot) = self.source.lock() {
            if let Some(source) = slot.as_ref() {
                return Arc::clone(source);
            }
        }
        let source = Arc::new(Mutex::new(AudioSource::new()));
        if let Ok(mut slot) = self.source.lock() {
            if slot.is_none() {
                *slot = Some(Arc::clone(&source));
            }
        }
        if let Ok(slot) = self.source.lock() {
            if let Some(attached) = slot.as_ref() {
                return Arc::clone(attached);
            }
        }
        source
    }

    /// Sets the volume, clamped to `0.0..=1.0` (linear; non-finite
    /// values become `0.0`).
    pub fn set_volume(&self, volume: f32) {
        if let Ok(mut dsp) = self.dsp.lock() {
            dsp.set_volume(volume);
        }
    }

    /// Current volume, `0.0..=1.0`.
    pub fn volume(&self) -> f32 {
        self.dsp.lock().map_or(1.0, |dsp| dsp.volume)
    }

    /// Replaces the equalizer, rebuilt at the output's sample rate
    /// with the given gains.
    pub fn set_eq(&self, eq: &Equalizer) {
        if let Ok(mut dsp) = self.dsp.lock() {
            dsp.set_eq(eq);
        }
    }

    /// The last computed FFT spectrum: [`SPECTRUM_BINS`] normalized
    /// values in `0.0..=1.0` (all zero before the first FFT). Only
    /// recomputed when a new FFT window completes; otherwise the
    /// previous snapshot is returned.
    pub fn spectrum_snapshot(&self) -> Vec<f32> {
        self.snapshot.lock().map_or_else(
            |_| vec![0.0_f32; SPECTRUM_BINS],
            |snapshot| snapshot.clone(),
        )
    }

    /// Handle for reading the spectrum from another thread.
    pub fn spectrum_handle(&self) -> SpectrumHandle {
        SpectrumHandle(Arc::clone(&self.snapshot))
    }

    /// Switches the FFT on or off. While off, the spectrum is all zero.
    pub fn set_spectrum_enabled(&self, enabled: bool) {
        self.spectrum_enabled.store(enabled, Ordering::Relaxed);
        if !enabled {
            if let Ok(mut snapshot) = self.snapshot.lock() {
                snapshot.fill(0.0);
            }
        }
    }

    /// Actual sample rate of the stream (may differ from the requested
    /// rate when `start` fell back to the device default).
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Actual channel count of the stream.
    pub fn channels(&self) -> u16 {
        self.channels
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::PlaySource;
    use std::path::Path;
    use std::time::{Duration, Instant};

    /// Committed 10 s stereo silence fixture (44.1 kHz, 128 kbit/s),
    /// resolved relative to this crate so the audio chain is exercised
    /// in CI without ffmpeg. Silence still proves the chain pulls and
    /// processes samples: rendering advances the source position and
    /// the FFT stays silent, unlike a broken render that pulls nothing.
    fn fixture_path() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/silence-10s.mp3")
            .canonicalize()
            .expect("10 s silence fixture should exist at tests/fixtures/silence-10s.mp3")
    }

    fn stereo_sine(freq_hz: f32, sample_rate: u32, frames: usize, amplitude: f32) -> Vec<f32> {
        (0..frames)
            .flat_map(|frame| {
                let phase =
                    2.0 * std::f32::consts::PI * freq_hz * frame as f32 / sample_rate as f32;
                let value = amplitude * phase.sin();
                [value, value]
            })
            .collect()
    }

    #[test]
    fn spectrum_snapshot_hat_laenge_1024_und_werte_zwischen_0_und_1() {
        let output = PlayerOutput::deferred(48_000, 2);

        let snapshot = output.spectrum_snapshot();

        assert_eq!(snapshot.len(), 1024);
        assert!(
            snapshot.iter().all(|value| (0.0..=1.0).contains(value)),
            "snapshot values must be normalized to 0.0..=1.0: {snapshot:?}"
        );
        assert!(snapshot.iter().all(|value| *value == 0.0));
    }

    #[test]
    fn set_volume_klammert_auf_0_bis_1() {
        let output = PlayerOutput::deferred(48_000, 2);

        output.set_volume(1.5);
        assert_eq!(output.volume(), 1.0);

        output.set_volume(-0.5);
        assert_eq!(output.volume(), 0.0);

        output.set_volume(0.25);
        assert_eq!(output.volume(), 0.25);

        output.set_volume(f32::NAN);
        assert_eq!(output.volume(), 0.0);
    }

    #[test]
    fn set_eq_uebernimmt_gains_und_baut_fuer_device_rate_auf() {
        let output = PlayerOutput::deferred(48_000, 2);
        let mut eq = Equalizer::new(44_100);
        eq.set_gain(0, 6.0);
        eq.set_gain(9, -3.0);

        output.set_eq(&eq);

        let dsp = output.dsp.lock().unwrap();
        assert_eq!(dsp.equalizer.sample_rate, 48_000);
        assert_eq!(dsp.equalizer.gains_db[0], 6.0);
        assert_eq!(dsp.equalizer.gains_db[9], -3.0);
        assert_eq!(dsp.equalizer.gains_db[5], 0.0);
    }

    #[test]
    fn retune_baut_eq_beim_fallback_rate_und_bewahrt_gains_und_volume() {
        // Regression: when `start` falls back to a device config with a
        // different sample rate, the DSP/EQ must be retuned to that
        // rate (not stay at the requested rate), preserving gains
        // and volume.
        let mut dsp = DspState::new(44_100);
        let mut eq = Equalizer::new(44_100);
        eq.set_gain(0, 6.0);
        eq.set_gain(9, -3.0);
        dsp.set_eq(&eq);
        dsp.set_volume(0.25);
        assert_eq!(dsp.equalizer.sample_rate, 44_100);

        dsp.retune(48_000);

        assert_eq!(dsp.equalizer.sample_rate, 48_000);
        assert_eq!(dsp.equalizer.gains_db[0], 6.0);
        assert_eq!(dsp.equalizer.gains_db[9], -3.0);
        assert_eq!(dsp.equalizer.gains_db[5], 0.0);
        assert_eq!(dsp.volume, 0.25);
    }

    #[test]
    fn start_mit_ungueltigen_werten_gibt_err() {
        assert!(PlayerOutput::start(0, 2).is_err());
        assert!(PlayerOutput::start(44_100, 0).is_err());
    }

    #[test]
    fn fft_stille_gibt_null_spektrum() {
        let mut analyzer = SpectrumAnalyzer::new();

        let spectrum = analyzer
            .push_samples(&vec![0.0_f32; FFT_SIZE])
            .expect("full window should produce a spectrum");

        assert_eq!(spectrum.len(), SPECTRUM_BINS);
        assert!(spectrum.iter().all(|value| *value == 0.0));
    }

    #[test]
    fn fft_kurzes_stueck_erzeugt_noch_kein_spektrum() {
        let mut analyzer = SpectrumAnalyzer::new();

        assert!(analyzer.push_samples(&vec![0.5_f32; 100]).is_none());
        assert!(analyzer
            .push_samples(&vec![0.5_f32; FFT_SIZE - 100])
            .is_some());
    }

    #[test]
    fn fft_sinus_hat_peak_beim_erwarteten_bin() {
        let sample_rate = 48_000_u32;
        let mut analyzer = SpectrumAnalyzer::new();

        // 1000 Hz at 48 kHz with a 2048-point FFT: bin ~= 1000*2048/48000 = 42.7
        let mono: Vec<f32> = (0..FFT_SIZE)
            .map(|frame| {
                0.5 * (2.0 * std::f32::consts::PI * 1000.0 * frame as f32 / sample_rate as f32)
                    .sin()
            })
            .collect();
        let spectrum = analyzer
            .push_samples(&mono)
            .expect("full window should produce a spectrum");

        assert_eq!(spectrum.len(), SPECTRUM_BINS);
        assert!(spectrum.iter().all(|value| (0.0..=1.0).contains(value)));
        let peak_bin = spectrum
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
            .expect("non-empty spectrum")
            .0;
        assert!(
            (41..=44).contains(&peak_bin),
            "expected peak near bin 43, got {peak_bin}"
        );
        assert!(
            (0.4..0.6).contains(&spectrum[peak_bin]),
            "peak for a 0.5-amplitude sine should be ~0.5, got {}",
            spectrum[peak_bin]
        );
    }

    #[test]
    fn dsp_strecke_flat_eq_und_volume_skalliert() {
        let mut dsp = DspState::new(48_000);
        let mut analyzer = SpectrumAnalyzer::new();
        dsp.set_volume(0.5);
        let mut samples = stereo_sine(440.0, 48_000, 128, 0.5);

        process_and_tap(&mut samples, &mut dsp, &mut analyzer);

        assert_eq!(samples.len(), 256);
        assert!(samples
            .iter()
            .zip(stereo_sine(440.0, 48_000, 128, 0.25).iter())
            .all(|(got, want)| (got - want).abs() < 1e-6));
    }

    #[test]
    fn dsp_strecke_volume_null_gibt_stille() {
        let mut dsp = DspState::new(48_000);
        let mut analyzer = SpectrumAnalyzer::new();
        dsp.set_volume(0.0);
        let mut samples = stereo_sine(440.0, 48_000, 64, 0.5);

        process_and_tap(&mut samples, &mut dsp, &mut analyzer);

        assert!(samples.iter().all(|value| *value == 0.0));
    }

    #[test]
    fn resampler_44100_nach_48000_erzeugt_richtige_anzahl() {
        let mut resampler = LinearResampler::new(44_100, 48_000);
        // 441 source frames = 0.01 s -> 480 target frames.
        let input: Vec<f32> = (0..441)
            .flat_map(|frame| [frame as f32, frame as f32])
            .collect();
        resampler.push(&input);

        let output = resampler.drain(480);

        assert!(
            (478..=480).contains(&(output.len() / 2)),
            "expected ~480 frames, got {}",
            output.len() / 2
        );
        assert_eq!(output[0], 0.0);
        assert_eq!(output[1], 0.0);
    }

    #[test]
    fn resampler_upsampling_interpoliert_ramp() {
        let mut resampler = LinearResampler::new(44_100, 88_200);
        let input: Vec<f32> = (0..11)
            .flat_map(|frame| [frame as f32, frame as f32])
            .collect();
        resampler.push(&input);

        let output = resampler.drain(20);

        assert_eq!(output.len(), 40, "expected 20 interpolated frames");
        for (index, want) in [0.0, 0.5, 1.0, 1.5, 2.0].iter().enumerate() {
            assert_eq!(output[index * 2], *want);
            assert_eq!(output[index * 2 + 1], *want);
        }
    }

    #[test]
    fn resampler_downsampling_nimmt_jedes_zweite_frame() {
        let mut resampler = LinearResampler::new(88_200, 44_100);
        let input: Vec<f32> = (0..11)
            .flat_map(|frame| [frame as f32, frame as f32])
            .collect();
        resampler.push(&input);

        let output = resampler.drain(6);

        assert_eq!(output.len() / 2, 5, "last frame is kept for interpolation");
        for (index, want) in [0.0, 2.0, 4.0, 6.0, 8.0].iter().enumerate() {
            assert_eq!(output[index * 2], *want);
        }
    }

    #[test]
    fn channel_umwandlung_stereo_nach_mono_mischt() {
        let mut out = [0.0_f32; 2];
        convert_channels(&[0.2, 0.6, 0.0, 0.0], 1, &mut out);
        assert_eq!(out, [0.4, 0.0]);
    }

    #[test]
    fn channel_umwandlung_stereo_nach_drei_kanäle_fuellt_rest_mit_stille() {
        let mut out = [0.0_f32; 6];
        convert_channels(&[0.1, 0.2, 0.3, 0.4], 3, &mut out);
        assert_eq!(out, [0.1, 0.2, 0.0, 0.3, 0.4, 0.0]);
    }

    #[test]
    fn channel_umwandlung_ohne_genug_input_bleibt_still() {
        let mut out = [0.9_f32; 4];
        convert_channels(&[0.1, 0.2], 2, &mut out);
        assert_eq!(out, [0.1, 0.2, 0.0, 0.0]);
    }

    #[test]
    fn render_ohne_source_gibt_stille_ohne_panic() {
        let dsp = Arc::new(Mutex::new(DspState::new(48_000)));
        let snapshot = Arc::new(Mutex::new(vec![0.0_f32; SPECTRUM_BINS]));
        let source = Arc::new(Mutex::new(None));
        let mut processor = OutputProcessor::new(48_000, 2, source, dsp, snapshot);

        let mut output = [0.7_f32; 256];
        processor.render(&mut output);

        assert!(output.iter().all(|value| *value == 0.0));
    }

    #[test]
    fn render_mit_source_spielt_stille_durch_dsp() {
        let mut source = AudioSource::new();
        source
            .play(&PlaySource::File(fixture_path()))
            .expect("play should succeed");
        let source_handle = Arc::new(Mutex::new(source));

        let dsp = Arc::new(Mutex::new(DspState::new(44_100)));
        let snapshot = Arc::new(Mutex::new(vec![0.0_f32; SPECTRUM_BINS]));
        let slot: SharedSource = Arc::new(Mutex::new(Some(Arc::clone(&source_handle))));
        let mut processor = OutputProcessor::new(44_100, 2, slot, dsp, snapshot.clone());

        // The fixture is silence, so the output and spectrum stay zero;
        // what proves the chain pulls and processes samples is that
        // rendering advances the source position (a render that pulled
        // nothing would leave it at 0).
        let mut output = vec![0.7_f32; 4096];
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            processor.render(&mut output);
            if source_handle.lock().unwrap().position() > 1.0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            source_handle.lock().unwrap().position() > 1.0,
            "expected rendering to consume more than 1 s of the fixture"
        );
        assert!(output.iter().all(|value| *value == 0.0));
        assert_eq!(snapshot.lock().unwrap().len(), SPECTRUM_BINS);
        assert!(snapshot.lock().unwrap().iter().all(|value| *value == 0.0));
    }

    #[test]
    fn render_resample_44100_nach_48000_spielt_ohne_speed_aenderung() {
        let mut source = AudioSource::new();
        source
            .play(&PlaySource::File(fixture_path()))
            .expect("play should succeed");
        assert_eq!(source.sample_rate(), 44_100);
        let source_handle = Arc::new(Mutex::new(source));

        let dsp = Arc::new(Mutex::new(DspState::new(48_000)));
        let snapshot = Arc::new(Mutex::new(vec![0.0_f32; SPECTRUM_BINS]));
        let slot: SharedSource = Arc::new(Mutex::new(Some(Arc::clone(&source_handle))));
        let mut processor = OutputProcessor::new(48_000, 2, slot, dsp, snapshot.clone());

        // Drain the whole 10 s fixture through the resampler. Silence
        // makes output-frame counting meaningless, so completion is
        // proved by the source reaching end-of-stream: rendering is
        // the only thing draining the ring buffer.
        let mut output = vec![0.0_f32; 4096];
        let deadline = Instant::now() + Duration::from_secs(10);
        while !source_handle.lock().unwrap().is_finished() && Instant::now() < deadline {
            processor.render(&mut output);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            source_handle.lock().unwrap().is_finished(),
            "expected resampled rendering to drain the fixture to EOF"
        );
        assert!(source_handle.lock().unwrap().position() > 9.0);
        assert!(output.iter().all(|value| *value == 0.0));
        assert_eq!(snapshot.lock().unwrap().len(), SPECTRUM_BINS);
    }

    #[test]
    fn start_erstellt_stream_auf_default_device_wenn_verfuegbar() {
        // Headless/CI hosts without an output device are skipped; on
        // a real device this exercises the cpal build/play path end
        // to end.
        let Ok(output) = PlayerOutput::start(44_100, 2) else {
            return;
        };
        assert!(output.sample_rate() > 0);
        assert!(output.channels() > 0);
        assert_eq!(output.spectrum_snapshot().len(), SPECTRUM_BINS);
        output.set_volume(0.5);
        assert_eq!(output.volume(), 0.5);
        // Dropping the output stops the stream.
        drop(output);
    }

    #[test]
    fn resample_zieht_nur_so_viel_quelle_wie_noetig() {
        let mut source = AudioSource::new();
        source
            .play(&PlaySource::File(fixture_path()))
            .expect("play should succeed");
        let handle = Arc::new(Mutex::new(source));
        let dsp = Arc::new(Mutex::new(DspState::new(48_000)));
        let snapshot = Arc::new(Mutex::new(vec![0.0_f32; SPECTRUM_BINS]));
        let slot: SharedSource = Arc::new(Mutex::new(Some(Arc::clone(&handle))));
        let mut processor = OutputProcessor::new(48_000, 2, slot, dsp, snapshot);

        // 5 s of output in small callbacks, slow enough for the decoder.
        let mut output = vec![0.0_f32; 512 * 2];
        for _ in 0..469 {
            processor.render(&mut output);
            std::thread::sleep(Duration::from_millis(1));
        }

        let backlog = processor.resampler.as_ref().unwrap().frames.len();
        assert!(backlog <= 4, "resampler hoards {backlog} frames");
        let position = handle.lock().unwrap().position();
        assert!((4.9..5.1).contains(&position), "consumed {position} s");
    }

    #[test]
    fn angehobener_eq_uebersteuert_nicht() {
        let mut eq = Equalizer::new(48_000);
        for (band, gain) in [6.0, 5.0, 4.0, 2.0, 1.0].into_iter().enumerate() {
            eq.set_gain(band, gain);
        }
        let mut dsp = DspState::new(48_000);
        dsp.set_eq(&eq);
        for freq in [31.0, 45.0, 62.0, 125.0, 1000.0] {
            let mut samples = stereo_sine(freq, 48_000, 48_000, 1.0);
            dsp.process(&mut samples);
            let peak = samples[48_000..]
                .iter()
                .fold(0.0_f32, |a, b| a.max(b.abs()));
            assert!(peak <= 1.01, "{freq} Hz peaks at {peak}");
        }
    }

    #[test]
    fn abgesenkter_eq_wird_nicht_zusaetzlich_leiser() {
        let mut eq = Equalizer::new(48_000);
        eq.set_gain(0, -12.0);
        let mut dsp = DspState::new(48_000);
        dsp.set_eq(&eq);
        let mut samples = stereo_sine(4000.0, 48_000, 48_000, 0.5);
        dsp.process(&mut samples);
        let peak = samples[48_000..]
            .iter()
            .fold(0.0_f32, |a, b| a.max(b.abs()));
        assert!((0.49..=0.51).contains(&peak), "peak {peak}");
    }

    #[test]
    fn set_eq_behaelt_den_filterzustand() {
        // Re-applying the same gains mid-signal must not be audible.
        let mut eq = Equalizer::new(48_000);
        eq.set_gain(1, 9.0);
        let render = |reapply: bool| {
            let mut dsp = DspState::new(48_000);
            dsp.set_eq(&eq);
            let mut samples = stereo_sine(62.0, 48_000, 4_000, 0.5);
            let (first, second) = samples.split_at_mut(4_000);
            dsp.process(first);
            if reapply {
                dsp.set_eq(&eq);
            }
            dsp.process(second);
            samples
        };
        assert_eq!(render(true), render(false));
    }

    #[test]
    fn eq_regler_hoch_macht_lauter() {
        let level = |gain: f32, freq: f32| {
            let mut eq = Equalizer::new(48_000);
            eq.set_gain(1, gain);
            let mut dsp = DspState::new(48_000);
            dsp.set_eq(&eq);
            let mut samples = stereo_sine(freq, 48_000, 48_000, 0.2);
            dsp.process(&mut samples);
            samples[48_000..]
                .iter()
                .fold(0.0_f32, |a, b| a.max(b.abs()))
        };
        assert!((0.39..0.41).contains(&level(6.0, 62.0)));
        assert!(level(12.0, 62.0) > 0.75);
        // The other frequencies keep their level.
        assert!((0.19..0.21).contains(&level(12.0, 4000.0)));
    }

    #[test]
    fn abgeschaltetes_spektrum_rechnet_nicht_und_ist_leer() {
        let output = PlayerOutput::deferred(48_000, 2);
        output.snapshot.lock().unwrap().fill(0.5);
        output.set_spectrum_enabled(false);
        assert!(output.spectrum_snapshot().iter().all(|bin| *bin == 0.0));
    }

    #[test]
    fn rebuild_oeffnet_den_strom_neu_wenn_geraet_verfuegbar() {
        let Ok(mut output) = PlayerOutput::start(44_100, 2) else {
            return;
        };
        output.set_volume(0.5);
        output.suspend();
        output.rebuild().expect("the device was available before");
        assert!(output.sample_rate() > 0);
        assert_eq!(output.volume(), 0.5);
        assert!(!output.take_failure());
    }
}
