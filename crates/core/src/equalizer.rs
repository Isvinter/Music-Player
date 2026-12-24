use biquad::{Biquad, Coefficients, DirectForm1, ToHertz, Type};

/// Minimum gain for any band, in decibels.
const MIN_GAIN_DB: f32 = -12.0;
/// Maximum gain for any band, in decibels.
const MAX_GAIN_DB: f32 = 12.0;
/// Q value of every peaking band (about one octave bandwidth).
const Q: f32 = 1.0;
/// Sample rate used by [`Equalizer::default`].
const DEFAULT_SAMPLE_RATE: u32 = 44_100;

/// A 10-band graphic equalizer: one peaking biquad per band, applied in
/// band order, with an independent filter state for the left and right
/// channels. `process` expects stereo-interleaved samples (`L, R, L, R, …`).
///
/// Gains are stored in decibels and clamped to −12…+12 dB by
/// [`Equalizer::set_gain`]; changing a gain rebuilds only that band's
/// filters (via `update_coefficients`, preserving filter state).
#[derive(Debug)]
pub struct Equalizer {
    pub gains_db: [f32; 10],
    pub sample_rate: u32,
    /// `filters[channel][band]`: channel 0 = left, 1 = right.
    filters: [[DirectForm1<f32>; 10]; 2],
}

impl Equalizer {
    pub const FREQUENCIES: [f32; 10] = [
        31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
    ];

    /// Creates a flat equalizer (all gains 0 dB) for `sample_rate` Hz.
    pub fn new(sample_rate: u32) -> Equalizer {
        let filters = [[DirectForm1::new(identity_coefficients()); 10]; 2];
        let mut equalizer = Equalizer {
            gains_db: [0.0; 10],
            sample_rate,
            filters,
        };
        equalizer.rebuild_all();
        equalizer
    }

    /// Resets all gains to 0 dB and rebuilds the filters.
    pub fn flat(&mut self) {
        self.gains_db = [0.0; 10];
        self.rebuild_all();
    }

    /// Sets the gain of `band` (0…9), clamped to −12…+12 dB, and rebuilds
    /// that band's filters. An out-of-range `band` is ignored.
    pub fn set_gain(&mut self, band: usize, db: f32) {
        if band >= Self::FREQUENCIES.len() {
            return;
        }
        self.gains_db[band] = db.clamp(MIN_GAIN_DB, MAX_GAIN_DB);
        self.rebuild_band(band);
    }

    /// Filters `samples` in place. The slice is treated as stereo-interleaved;
    /// a trailing single sample (odd length) is filtered through the left
    /// channel only. The length of `samples` never changes.
    pub fn process(&mut self, samples: &mut [f32]) {
        for chunk in samples.chunks_mut(2) {
            match chunk {
                [left, right] => {
                    *left = self.run_channel(0, *left);
                    *right = self.run_channel(1, *right);
                }
                [single] => {
                    *single = self.run_channel(0, *single);
                }
                _ => {}
            }
        }
    }

    /// Largest gain (linear, at least `1.0`) the active bands produce
    /// together at any audible frequency. Neighbouring bands overlap, so
    /// this can exceed the highest single band gain.
    pub fn peak_gain(&self) -> f32 {
        const STEPS: usize = 256;
        const LOWEST_HZ: f32 = 20.0;
        let nyquist = self.sample_rate as f32 / 2.0;
        if nyquist <= LOWEST_HZ {
            return 1.0;
        }
        let bands: Vec<Coefficients<f32>> = (0..Self::FREQUENCIES.len())
            .filter(|&band| self.gains_db[band] != 0.0)
            .map(|band| {
                make_coefficients(
                    Self::FREQUENCIES[band],
                    self.gains_db[band],
                    self.sample_rate,
                )
            })
            .collect();
        (0..STEPS)
            .map(|step| {
                let hz = LOWEST_HZ * (nyquist / LOWEST_HZ).powf(step as f32 / STEPS as f32);
                bands
                    .iter()
                    .map(|band| magnitude_at(band, hz / self.sample_rate as f32))
                    .product()
            })
            .fold(1.0, f32::max)
    }

    fn run_channel(&mut self, channel: usize, sample: f32) -> f32 {
        let mut value = sample;
        for band in 0..Self::FREQUENCIES.len() {
            // A 0 dB band is the identity; bypassing it keeps a flat
            // equalizer bit-exact instead of accumulating filter round-off.
            if self.gains_db[band] != 0.0 {
                value = self.filters[channel][band].run(value);
            }
        }
        value
    }

    fn rebuild_band(&mut self, band: usize) {
        let gain = self.gains_db[band];
        let coefficients = make_coefficients(Self::FREQUENCIES[band], gain, self.sample_rate);
        for channel in 0..2 {
            self.filters[channel][band].update_coefficients(coefficients);
            if gain == 0.0 {
                // Bypassed while zero; clear stale state so re-enabling
                // the band starts clean instead of ringing from old input.
                self.filters[channel][band].reset_state();
            }
        }
    }

    fn rebuild_all(&mut self) {
        for band in 0..Self::FREQUENCIES.len() {
            self.rebuild_band(band);
        }
    }
}

impl Default for Equalizer {
    fn default() -> Equalizer {
        Equalizer::new(DEFAULT_SAMPLE_RATE)
    }
}

/// Magnitude response of one biquad at `cycles` per sample. Computed in
/// `f64`: low bands subtract nearly equal numbers.
fn magnitude_at(filter: &Coefficients<f32>, cycles: f32) -> f32 {
    let omega = 2.0 * std::f64::consts::PI * f64::from(cycles);
    let (sin1, cos1) = omega.sin_cos();
    let (sin2, cos2) = (2.0 * omega).sin_cos();
    let magnitude = |c0: f64, c1: f32, c2: f32| {
        let (c1, c2) = (f64::from(c1), f64::from(c2));
        (c0 + c1 * cos1 + c2 * cos2).hypot(c1 * sin1 + c2 * sin2)
    };
    (magnitude(f64::from(filter.b0), filter.b1, filter.b2) / magnitude(1.0, filter.a1, filter.a2))
        as f32
}

/// Identity coefficients (y = x), used as a safe fallback when a band
/// cannot be built for the sample rate (e.g. its frequency is at or above
/// Nyquist).
fn identity_coefficients() -> Coefficients<f32> {
    Coefficients {
        b0: 1.0,
        b1: 0.0,
        b2: 0.0,
        a1: 0.0,
        a2: 0.0,
    }
}

fn make_coefficients(freq_hz: f32, gain_db: f32, sample_rate: u32) -> Coefficients<f32> {
    if sample_rate == 0 {
        return identity_coefficients();
    }
    Coefficients::from_params(
        Type::PeakingEQ(gain_db),
        (sample_rate as f32).hz(),
        freq_hz.hz(),
        Q,
    )
    .unwrap_or_else(|_| identity_coefficients())
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// Sum of squares over the second half of the buffer (stereo-interleaved).
    fn energy_second_half(samples: &[f32]) -> f32 {
        samples[samples.len() / 2..].iter().map(|s| s * s).sum()
    }

    #[test]
    fn flat_alle_gains_null_veraendert_samples_nicht() {
        let mut eq = Equalizer::new(48_000);
        let mut samples = stereo_sine(440.0, 48_000, 4_800, 0.5);
        let original = samples.clone();

        eq.process(&mut samples);

        assert_eq!(eq.gains_db, [0.0; 10]);
        // 0 dB bands are bypassed, so a flat EQ is bit-exact.
        assert_eq!(samples, original);
    }

    #[test]
    fn frequenzen_sind_die_zehn_standardbaender() {
        assert_eq!(
            Equalizer::FREQUENCIES,
            [31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0]
        );
    }

    #[test]
    fn set_gain_klammert_auf_minus12_bis_plus12_db() {
        let mut eq = Equalizer::new(48_000);

        eq.set_gain(0, 20.0);
        eq.set_gain(1, -20.0);
        eq.set_gain(2, 5.5);

        assert_eq!(eq.gains_db[0], 12.0);
        assert_eq!(eq.gains_db[1], -12.0);
        assert_eq!(eq.gains_db[2], 5.5);
    }

    #[test]
    fn set_gain_ausserhalb_des_bereichs_aendert_nichts() {
        let mut eq = Equalizer::new(48_000);

        eq.set_gain(10, 12.0);
        eq.set_gain(usize::MAX, 12.0);

        assert_eq!(eq.gains_db, [0.0; 10]);
    }

    #[test]
    fn sinus_31hz_plus12_db_laeter_als_minus12_db() {
        let sample_rate = 48_000;

        let mut boosted = Equalizer::new(sample_rate);
        boosted.set_gain(0, 12.0);
        let mut boosted_samples = stereo_sine(31.0, sample_rate, sample_rate as usize, 0.5);
        boosted.process(&mut boosted_samples);

        let mut cut = Equalizer::new(sample_rate);
        cut.set_gain(0, -12.0);
        let mut cut_samples = stereo_sine(31.0, sample_rate, sample_rate as usize, 0.5);
        cut.process(&mut cut_samples);

        assert!(
            energy_second_half(&boosted_samples) > energy_second_half(&cut_samples),
            "expected +12 dB energy ({}) > -12 dB energy ({})",
            energy_second_half(&boosted_samples),
            energy_second_half(&cut_samples)
        );
    }

    #[test]
    fn process_veraendert_laenge_nicht() {
        let mut eq = Equalizer::new(48_000);

        let mut empty: Vec<f32> = Vec::new();
        eq.process(&mut empty);
        assert_eq!(empty.len(), 0);

        let mut samples = stereo_sine(440.0, 48_000, 1_000, 0.5);
        let len_before = samples.len();
        eq.process(&mut samples);
        assert_eq!(samples.len(), len_before);
    }

    #[test]
    fn flat_stellt_gains_und_verhalten_wieder_her() {
        let mut eq = Equalizer::new(48_000);
        eq.set_gain(0, 12.0);
        eq.set_gain(9, -12.0);

        eq.flat();

        assert_eq!(eq.gains_db, [0.0; 10]);
        let mut samples = stereo_sine(440.0, 48_000, 4_800, 0.5);
        let original = samples.clone();
        eq.process(&mut samples);
        // 0 dB bands are bypassed, so a flat EQ is bit-exact.
        assert_eq!(samples, original);
    }
}
