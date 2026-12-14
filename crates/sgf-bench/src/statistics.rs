//! Dependency-free statistical summaries for paired benchmark experiments.
#![forbid(unsafe_code)]

use std::fmt;

/// Descriptive statistics for a finite, non-empty sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SampleSummary {
    /// Number of observations.
    pub count: usize,
    /// Arithmetic mean.
    pub mean: f64,
    /// Median.
    pub median: f64,
    /// Sample standard deviation (Bessel-corrected); zero for one observation.
    pub sample_std_dev: f64,
    /// Sample standard deviation divided by absolute mean; absent when mean is zero.
    pub coefficient_of_variation: Option<f64>,
    /// Smallest observation.
    pub min: f64,
    /// Largest observation.
    pub max: f64,
}

/// Paired comparison for a metric where lower values are better.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PairedComparison {
    /// Baseline sample summary.
    pub baseline: SampleSummary,
    /// Candidate sample summary.
    pub candidate: SampleSummary,
    /// Per-pair improvement (baseline minus candidate) summary.
    pub improvement: SampleSummary,
    /// Number of pairs where candidate is lower than baseline.
    pub candidate_wins: usize,
    /// Number of pairs where candidate is higher than baseline.
    pub candidate_losses: usize,
    /// Number of exactly equal pairs.
    pub ties: usize,
}

/// Errors returned when benchmark samples cannot be summarized.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StatisticsError {
    /// The sample contains no observations.
    EmptySample,
    /// At least one observation is NaN or infinite.
    NonFiniteValue,
    /// Finite observations produced an unrepresentable intermediate result.
    NonFiniteResult,
    /// Paired samples have different lengths.
    LengthMismatch,
}

impl fmt::Display for StatisticsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::EmptySample => "benchmark sample is empty",
            Self::NonFiniteValue => "benchmark sample contains a non-finite value",
            Self::NonFiniteResult => "benchmark statistics exceed the finite f64 range",
            Self::LengthMismatch => "paired benchmark samples have different lengths",
        };
        formatter.write_str(message)
    }
}

impl std::error::Error for StatisticsError {}

/// Computes descriptive statistics without external dependencies.
///
/// # Errors
///
/// Returns StatisticsError::EmptySample for an empty sample,
/// StatisticsError::NonFiniteValue when an input is not finite, or
/// StatisticsError::NonFiniteResult when a statistic cannot be represented as f64.
pub fn summarize(samples: &[f64]) -> Result<SampleSummary, StatisticsError> {
    if samples.is_empty() {
        return Err(StatisticsError::EmptySample);
    }
    if samples.iter().any(|value| !value.is_finite()) {
        return Err(StatisticsError::NonFiniteValue);
    }

    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);

    let count = samples.len();
    let mean = samples
        .iter()
        .map(|value| value / count as f64)
        .sum::<f64>();
    if !mean.is_finite() {
        return Err(StatisticsError::NonFiniteResult);
    }

    // Scaled sum-of-squares avoids overflowing delta * delta when the
    // standard deviation itself is still representable as f64.
    let mut scale = 0.0_f64;
    let mut sum_squares = 1.0_f64;
    for value in samples {
        let deviation = (value - mean).abs();
        if !deviation.is_finite() {
            return Err(StatisticsError::NonFiniteResult);
        }
        if deviation == 0.0 {
            continue;
        }
        if scale < deviation {
            let ratio = scale / deviation;
            sum_squares = 1.0 + sum_squares * ratio * ratio;
            scale = deviation;
        } else {
            let ratio = deviation / scale;
            sum_squares += ratio * ratio;
        }
    }
    let sample_std_dev = if count > 1 {
        scale * (sum_squares / (count - 1) as f64).sqrt()
    } else {
        0.0
    };
    if !sample_std_dev.is_finite() {
        return Err(StatisticsError::NonFiniteResult);
    }

    let median = if count.is_multiple_of(2) {
        sorted[count / 2 - 1] / 2.0 + sorted[count / 2] / 2.0
    } else {
        sorted[count / 2]
    };
    let coefficient_of_variation = if mean == 0.0 {
        None
    } else {
        let value = sample_std_dev / mean.abs();
        if !value.is_finite() {
            return Err(StatisticsError::NonFiniteResult);
        }
        Some(value)
    };

    Ok(SampleSummary {
        count,
        mean,
        median,
        sample_std_dev,
        coefficient_of_variation,
        min: sorted[0],
        max: sorted[count - 1],
    })
}

/// Compares paired measurements; positive improvements favor the candidate.
///
/// Pair order is significant: each baseline observation is compared with the candidate
/// observation from the same seed, trace, or round. This helper does not infer causality
/// or confidence intervals; callers must preserve the experimental pairing protocol.
///
/// # Errors
///
/// Returns StatisticsError::LengthMismatch when sample lengths differ and propagates
/// empty, non-finite-input, or unrepresentable-result errors from summarize.
pub fn compare_paired(
    baseline: &[f64],
    candidate: &[f64],
) -> Result<PairedComparison, StatisticsError> {
    if baseline.len() != candidate.len() {
        return Err(StatisticsError::LengthMismatch);
    }
    let baseline_summary = summarize(baseline)?;
    let candidate_summary = summarize(candidate)?;
    let mut improvements = Vec::with_capacity(baseline.len());
    let mut candidate_wins = 0;
    let mut candidate_losses = 0;
    let mut ties = 0;

    for (before, after) in baseline.iter().zip(candidate) {
        let improvement = before - after;
        if !improvement.is_finite() {
            return Err(StatisticsError::NonFiniteResult);
        }
        improvements.push(improvement);
        match after.total_cmp(before) {
            std::cmp::Ordering::Less => candidate_wins += 1,
            std::cmp::Ordering::Greater => candidate_losses += 1,
            std::cmp::Ordering::Equal => ties += 1,
        }
    }

    Ok(PairedComparison {
        baseline: baseline_summary,
        candidate: candidate_summary,
        improvement: summarize(&improvements)?,
        candidate_wins,
        candidate_losses,
        ties,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summarizes_odd_and_even_samples() {
        let odd = summarize(&[9.0, 1.0, 5.0]).unwrap();
        assert_eq!(odd.median, 5.0);
        assert_eq!(odd.min, 1.0);
        assert_eq!(odd.max, 9.0);

        let even = summarize(&[4.0, 2.0, 8.0, 6.0]).unwrap();
        assert_eq!(even.median, 5.0);
        assert_eq!(even.mean, 5.0);
    }

    #[test]
    fn single_sample_has_zero_dispersion() {
        let summary = summarize(&[7.0]).unwrap();
        assert_eq!(summary.sample_std_dev, 0.0);
        assert_eq!(summary.coefficient_of_variation, Some(0.0));
    }

    #[test]
    fn zero_mean_has_no_coefficient_of_variation() {
        assert_eq!(
            summarize(&[-1.0, 1.0]).unwrap().coefficient_of_variation,
            None
        );
    }

    #[test]
    fn large_equal_values_keep_a_finite_mean() {
        let summary = summarize(&[f64::MAX, f64::MAX]).unwrap();
        assert_eq!(summary.mean, f64::MAX);
        assert_eq!(summary.sample_std_dev, 0.0);
    }


    #[test]
    fn large_finite_dispersion_does_not_overflow_intermediate_squares() {
        let summary = summarize(&[0.0, 1.0e200]).unwrap();
        assert!(summary.sample_std_dev.is_finite());
        assert!((summary.sample_std_dev / 7.071_067_811_865_475e199 - 1.0).abs() < 1e-14);

        let symmetric = summarize(&[-f64::MAX, 0.0, f64::MAX]).unwrap();
        assert_eq!(symmetric.sample_std_dev, f64::MAX);
    }

    #[test]
    fn rejects_unrepresentable_dispersion_and_pair_deltas() {
        assert_eq!(
            summarize(&[f64::MAX, -f64::MAX]),
            Err(StatisticsError::NonFiniteResult)
        );
        assert_eq!(
            compare_paired(&[f64::MAX], &[-f64::MAX]),
            Err(StatisticsError::NonFiniteResult)
        );
    }

    #[test]
    fn paired_comparison_preserves_pairing_and_direction() {
        let result = compare_paired(&[10.0, 12.0, 8.0], &[9.0, 13.0, 8.0]).unwrap();
        assert_eq!(result.candidate_wins, 1);
        assert_eq!(result.candidate_losses, 1);
        assert_eq!(result.ties, 1);
        assert_eq!(result.improvement.mean, 0.0);
    }

    #[test]
    fn rejects_invalid_samples_and_pair_lengths() {
        assert_eq!(summarize(&[]), Err(StatisticsError::EmptySample));
        assert_eq!(
            summarize(&[1.0, f64::NAN]),
            Err(StatisticsError::NonFiniteValue)
        );
        assert_eq!(
            compare_paired(&[1.0], &[1.0, 2.0]),
            Err(StatisticsError::LengthMismatch)
        );
    }
}
