//! Turns FFT snapshots into visualizer bars.

/// Clamps a spectrum value to `0.0..=1.0`; non-finite values become
/// `0.0`. Snapshots are already normalized, this only guards against
/// engines that return anything else.
pub fn sanitize(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Aggregates `snapshot` into `bars` values with a logarithmic
/// frequency distribution, taking the maximum of each bar's FFT bins.
///
/// Bin 0 (DC) is skipped and the remaining bins are partitioned
/// exponentially from bin 1 to the last bin, so every bar covers at
/// least one bin (each bin exactly once when there are at least as
/// many bins as bars). Returns an empty vector for `bars == 0`, and
/// all zeros for an empty snapshot.
pub fn aggregate_bars(snapshot: &[f32], bars: usize) -> Vec<f32> {
    if bars == 0 {
        return Vec::new();
    }
    if snapshot.is_empty() {
        return vec![0.0; bars];
    }
    if snapshot.len() == 1 {
        return vec![sanitize(snapshot[0]); bars];
    }
    let first = 1usize;
    let last = snapshot.len();
    let ratio = last as f32 / first as f32;
    // Boundaries of the partition, starting at `first` and ending at
    // `last`. With at least as many bins as bars they are strictly
    // increasing, reserving one bin per remaining bar; with more bars
    // than bins they may repeat, and the shared bin is reused.
    let mut boundaries = Vec::with_capacity(bars + 1);
    boundaries.push(first);
    for index in 1..bars {
        let ideal = (first as f32 * ratio.powf(index as f32 / bars as f32)).round() as usize;
        let previous = *boundaries.last().expect("first boundary pushed");
        let next = if bars <= last - first {
            ideal.max(previous + 1).min(last - (bars - index))
        } else {
            ideal.min(last - 1)
        };
        boundaries.push(next);
    }
    boundaries.push(last);
    (0..bars)
        .map(|index| {
            let (start, end) = (boundaries[index], boundaries[index + 1]);
            if end > start {
                snapshot[start..end]
                    .iter()
                    .map(|&value| sanitize(value))
                    .fold(0.0, f32::max)
            } else {
                // Degenerate (more bars than bins): reuse the shared bin.
                sanitize(snapshot[start])
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aggregation_leeres_spektrum_gibt_null_balken() {
        assert_eq!(aggregate_bars(&[], 16), vec![0.0; 16]);
        assert_eq!(aggregate_bars(&[], 0), Vec::<f32>::new());
    }

    #[test]
    fn aggregation_null_balken_gibt_leeres_ergebnis() {
        assert_eq!(aggregate_bars(&[0.5; 1024], 0), Vec::<f32>::new());
    }

    #[test]
    fn aggregation_flaches_spektrum_gibt_gleiche_balken() {
        assert_eq!(aggregate_bars(&[0.5; 1024], 16), vec![0.5; 16]);
        assert_eq!(aggregate_bars(&[0.5; 1024], 32), vec![0.5; 32]);
        assert_eq!(aggregate_bars(&[0.5; 1024], 64), vec![0.5; 64]);
    }

    #[test]
    fn aggregation_nimmt_maximum_und_ueberspringt_dc_bin() {
        // 4 Bins, 2 Balken: Grenzen [1, 2, 4] — Balken 0 = Bin 1,
        // Balken 1 = Bins 2..4. Der DC-Bin 0 (1.0) wird ignoriert.
        assert_eq!(aggregate_bars(&[1.0, 0.2, 0.9, 0.1], 2), vec![0.2, 0.9]);
    }

    #[test]
    fn aggregation_ein_bin_gibt_diesen_wert_fuer_alle_balken() {
        assert_eq!(aggregate_bars(&[0.7], 4), vec![0.7; 4]);
    }

    #[test]
    fn aggregation_klammert_und_saeubert_werte() {
        // Grenzen wie oben: Balken 0 = Bin 1 (NaN -> 0), Balken 1 =
        // Bins 2..4 (1.7 -> 1.0, -0.5 -> 0.0).
        assert_eq!(
            aggregate_bars(&[0.0, f32::NAN, 1.7, -0.5], 2),
            vec![0.0, 1.0]
        );
    }

    #[test]
    fn aggregation_logarithmisch_peak_nur_in_einem_balk() {
        let mut low_peak = vec![0.0; 1024];
        low_peak[1] = 0.8;
        let bars = aggregate_bars(&low_peak, 16);
        assert_eq!(bars.len(), 16);
        assert_eq!(bars[0], 0.8);
        assert!(
            bars[1..].iter().all(|&value| value == 0.0),
            "low-frequency peak must only appear in the first bar: {bars:?}"
        );

        let mut high_peak = vec![0.0; 1024];
        high_peak[1000] = 0.9;
        let bars = aggregate_bars(&high_peak, 32);
        assert_eq!(bars.len(), 32);
        assert_eq!(*bars.last().unwrap(), 0.9);
        assert!(
            bars[..bars.len() - 1].iter().all(|&value| value == 0.0),
            "high-frequency peak must only appear in the last bar: {bars:?}"
        );
    }

    #[test]
    fn aggregation_mehr_balken_als_bins_erzeugt_trotzdem_jeden_balk() {
        let bars = aggregate_bars(&[0.0, 0.3, 0.6, 0.9], 16);
        assert_eq!(bars.len(), 16);
        assert!(bars.iter().all(|&value| (0.0..=0.9).contains(&value)));
        // Jeder Bin gehoert zu mindestens einem Balk, das Maximum
        // des Spektrums taucht also irgendwo auf.
        assert_eq!(bars.iter().copied().fold(0.0, f32::max), 0.9);
    }
}
