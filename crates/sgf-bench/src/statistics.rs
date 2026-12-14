//! Dependency-free statistical summaries for paired benchmark experiments.
#![forbid(unsafe_code)]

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
    /// Paired samples have different lengths.
    LengthMismatch,
}

/// Computes descriptive statistics without external dependencies.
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
    let mean = samples.iter().sum::<f64>() / count as f64;
    let squared_deviation = samples
        .iter()
        .map(|value| {
            let delta = value - mean;
            delta * delta
        })
        .sum::<f64>();
    let sample_std_dev = if count > 1 {
        (squared_deviation / (count - 1) as f64).sqrt()
    } else {
        0.0
    };
    let median = if count % 2 == 0 {
        sorted[count / 2 - 1] / 2.0 + sorted[count / 2] / 2.0
    } else {
        sorted[count / 2]
    };

    Ok(SampleSummary {
        count,
        mean,
        median,
        sample_std_dev,
        coefficient_of_variation: (mean != 0.0)
            .then_some(sample_std_dev / mean.abs()),
        min: sorted[0],
        max: sorted[count - 1],
    })
}

/// Compares paired measurements; positive improvements favor the candidate.
///
/// Pair order is significant: each baseline observation is compared with the candidate
/// observation from the same seed, trace, or round. This helper does not infer causality
/// or confidence intervals; callers must preserve the experimental pairing protocol.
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
        improvements.push(before - after);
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
