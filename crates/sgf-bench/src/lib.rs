//! Synthetic attention baselines and payload accounting helpers.
#![forbid(unsafe_code)]

/// Read-only, generation-fenced validation of APP proposals for exact physical replicas.
pub mod core_app_eviction;
pub mod core_app_reconcile;
pub use core_app_eviction::{
    CoreReplicaEvictionError, CoreReplicaEvictionProposal, CoreReplicaEvictionResponse,
    CoreReplicaEvictionResponseError,
};
pub mod core_app_replay;
/// Input adapter for already-committed incremental CoRE replica lifecycle events.
/// Stateful APP consumers should apply these operations through
/// [`CoreReplicaResidencyState`] so snapshots and events share one sequence fence.
pub mod core_app_replica_lifecycle;
/// Input adapter for authoritative, point-in-time CoRE residency snapshots.
/// Stateful APP consumers should reconcile snapshots through [`CoreReplicaResidencyState`].
pub mod core_app_residency;
/// Canonical stateful APP-side projection combining CoRE snapshots and committed lifecycle events.
pub mod core_app_residency_state;
pub use core_app_residency_state::{
    CoreReplicaResidencyError, CoreReplicaResidencyState, CoreResidencyEventOutcome,
    CoreResidencySnapshotOutcome,
};
pub mod core_replay;
pub mod core_tiered_replay;
pub mod resource_model;
pub mod resource_timeline;
pub mod simulator;
pub mod statistics;
pub mod tiered;
pub mod traces;

use sgf_core::{MemoryRecord, SgfError};
use sgf_field::RecentWindow;

/// Summary of memory retained by the exact-window baseline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WindowMetrics {
    /// Number of records currently retained in the recent window.
    pub records: usize,
    /// Sum of retained payload lengths, excluding allocator/container overhead.
    pub payload_bytes: usize,
}

/// Error metrics comparing an approximate output with a reference output.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AttentionError {
    /// Largest absolute component-wise difference between reference and candidate.
    pub max_absolute_error: f64,
    /// Mean of squared component-wise differences between reference and candidate.
    pub mean_squared_error: f64,
}

/// Reports payload-only metrics; allocator and container overhead are intentionally excluded.
#[must_use]
pub fn measure_window(window: &RecentWindow) -> WindowMetrics {
    WindowMetrics {
        records: window.records().count(),
        payload_bytes: window.payload_bytes(),
    }
}

/// Computes the number of source bytes in a record set.
#[must_use]
pub fn source_bytes(records: &[MemoryRecord]) -> usize {
    records.iter().map(|record| record.payload.len()).sum()
}

/// Computes full, uncompressed softmax attention for small synthetic vector workloads.
///
/// # Errors
///
/// Returns [`SgfError::InvalidInput`] if the inputs are empty or misaligned, vector
/// dimensions differ, an input is non-finite, or the softmax normalization is invalid.
pub fn full_attention(
    query: &[f32],
    keys: &[Vec<f32>],
    values: &[Vec<f32>],
) -> Result<Vec<f32>, SgfError> {
    if keys.is_empty() || keys.len() != values.len() || query.is_empty() {
        return Err(SgfError::InvalidInput(
            "attention inputs must be non-empty and aligned",
        ));
    }
    let value_dimension = values[0].len();
    if value_dimension == 0
        || keys.iter().any(|key| key.len() != query.len())
        || values.iter().any(|value| value.len() != value_dimension)
    {
        return Err(SgfError::InvalidInput(
            "attention vector dimensions are inconsistent",
        ));
    }
    if query
        .iter()
        .chain(keys.iter().flatten())
        .chain(values.iter().flatten())
        .any(|value| !value.is_finite())
    {
        return Err(SgfError::InvalidInput(
            "attention input contains a non-finite value",
        ));
    }

    let logits = keys
        .iter()
        .map(|key| {
            query
                .iter()
                .zip(key)
                .map(|(left, right)| f64::from(*left) * f64::from(*right))
                .sum::<f64>()
        })
        .collect::<Vec<_>>();
    let maximum = logits.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let weights = logits
        .iter()
        .map(|logit| (logit - maximum).exp())
        .collect::<Vec<_>>();
    let denominator = weights.iter().sum::<f64>();
    if !denominator.is_finite() || denominator == 0.0 {
        return Err(SgfError::InvalidInput(
            "attention normalization is not finite",
        ));
    }

    let mut output = vec![0.0_f64; value_dimension];
    for (value, weight) in values.iter().zip(weights) {
        for (sum, component) in output.iter_mut().zip(value) {
            *sum += (weight / denominator) * f64::from(*component);
        }
    }
    Ok(output.into_iter().map(|value| value as f32).collect())
}

/// Computes max absolute error and mean squared error for equal-length vectors.
///
/// # Errors
///
/// Returns [`SgfError::InvalidInput`] if either vector is empty, their lengths differ,
/// or any component is non-finite.
pub fn attention_error(reference: &[f32], candidate: &[f32]) -> Result<AttentionError, SgfError> {
    if reference.is_empty() || reference.len() != candidate.len() {
        return Err(SgfError::InvalidInput(
            "attention outputs must be non-empty and equal length",
        ));
    }
    if reference
        .iter()
        .chain(candidate)
        .any(|value| !value.is_finite())
    {
        return Err(SgfError::InvalidInput(
            "attention output contains a non-finite value",
        ));
    }
    let mut maximum = 0.0_f64;
    let mut squared_sum = 0.0_f64;
    for (expected, actual) in reference.iter().zip(candidate) {
        let difference = f64::from(*expected) - f64::from(*actual);
        maximum = maximum.max(difference.abs());
        squared_sum += difference * difference;
    }
    Ok(AttentionError {
        max_absolute_error: maximum,
        mean_squared_error: squared_sum / reference.len() as f64,
    })
}

/// Result of comparing one fixed-capacity field against exact full attention.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldEvaluation {
    /// Approximate output produced by the semantic field.
    pub output: Vec<f32>,
    /// Component-wise error against exact full attention.
    pub error: AttentionError,
    /// Number of resident wells after all observations were ingested.
    pub resident_slots: usize,
    /// Total number of input observations represented by the field.
    pub represented_tokens: u64,
}

/// Evaluates one deterministic vector workload against exact full attention.
///
/// Input keys and values are paired by index. Synthetic provenance is generated
/// solely to satisfy the field's audit contract; it does not represent a real session.
///
/// # Errors
///
/// Returns SgfError::InvalidInput for invalid attention inputs, a zero slot
/// budget, or an input count that cannot be represented by the field's u64 IDs.
pub fn evaluate_field_attention(
    query: &[f32],
    keys: &[Vec<f32>],
    values: &[Vec<f32>],
    slot_capacity: usize,
    weights: sgf_field::MergeWeights,
) -> Result<FieldEvaluation, SgfError> {
    use sgf_core::{SessionId, TokenPosition, TokenRange};
    use sgf_field::{Provenance, SemanticField, TokenObservation};

    let represented_tokens = u64::try_from(keys.len())
        .map_err(|_| SgfError::InvalidInput("benchmark input count exceeds u64"))?;
    let reference = full_attention(query, keys, values)?;
    let mut field = SemanticField::new(
        slot_capacity,
        query.len(),
        values.first().map_or(0, Vec::len),
        weights,
    )?;
    let session = SessionId::new("synthetic-benchmark")?;

    for (index, (key, value)) in keys.iter().zip(values).enumerate() {
        let record_id = u64::try_from(index)
            .map_err(|_| SgfError::InvalidInput("benchmark input count exceeds u64"))?;
        let end = record_id
            .checked_add(1)
            .ok_or(SgfError::InvalidInput("benchmark position exceeds u64"))?;
        field.ingest(TokenObservation {
            key: key.clone(),
            value: value.clone(),
            position: TokenPosition::new(record_id),
            provenance: Provenance {
                record_id,
                session: session.clone(),
                range: TokenRange::new(TokenPosition::new(record_id), TokenPosition::new(end))?,
            },
        })?;
    }

    let output = field.attend(query)?;
    let error = attention_error(&reference, &output)?;
    Ok(FieldEvaluation {
        output,
        error,
        resident_slots: field.len(),
        represented_tokens,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluator_reports_exact_control_and_compressed_error() {
        use sgf_field::MergeWeights;

        let keys = vec![vec![2.0], vec![2.0], vec![2.0]];
        let values = vec![vec![1.0], vec![3.0], vec![5.0]];
        let result =
            evaluate_field_attention(&[0.5], &keys, &values, 1, MergeWeights::default()).unwrap();

        assert_eq!(result.resident_slots, 1);
        assert_eq!(result.represented_tokens, 3);
        assert!(result.error.max_absolute_error < 1e-6);
        assert!(result.error.mean_squared_error < 1e-12);
    }

    #[test]
    fn evaluator_exposes_heterogeneous_key_approximation_error() {
        use sgf_field::MergeWeights;

        let keys = vec![vec![-4.0], vec![0.0], vec![4.0]];
        let values = vec![vec![-2.0], vec![0.0], vec![2.0]];
        let result =
            evaluate_field_attention(&[1.0], &keys, &values, 1, MergeWeights::default()).unwrap();

        assert_eq!(result.resident_slots, 1);
        assert_eq!(result.represented_tokens, 3);
        assert!(result.error.max_absolute_error > 0.0);
    }

    #[test]
    fn full_attention_is_mean_when_all_keys_are_identical() {
        let output =
            full_attention(&[0.25], &[vec![2.0], vec![2.0]], &[vec![2.0], vec![4.0]]).unwrap();
        assert!((output[0] - 3.0).abs() < 1e-6);
    }

    #[test]
    fn attention_error_reports_expected_metrics() {
        let error = attention_error(&[1.0, 3.0], &[2.0, 1.0]).unwrap();
        assert_eq!(error.max_absolute_error, 2.0);
        assert_eq!(error.mean_squared_error, 2.5);
    }

    #[test]
    fn identical_key_field_matches_full_attention() {
        use sgf_core::{SessionId, TokenPosition, TokenRange};
        use sgf_field::{MergeWeights, Provenance, SemanticField, TokenObservation};

        let mut field = SemanticField::new(1, 1, 1, MergeWeights::default()).unwrap();
        for (record_id, position, value) in [(1, 0, 2.0), (2, 1, 4.0)] {
            field
                .ingest(TokenObservation {
                    key: vec![2.0],
                    value: vec![value],
                    position: TokenPosition::new(position),
                    provenance: Provenance {
                        record_id,
                        session: SessionId::new("bench").unwrap(),
                        range: TokenRange::new(
                            TokenPosition::new(position),
                            TokenPosition::new(position + 1),
                        )
                        .unwrap(),
                    },
                })
                .unwrap();
        }
        let reference =
            full_attention(&[0.5], &[vec![2.0], vec![2.0]], &[vec![2.0], vec![4.0]]).unwrap();
        let candidate = field.attend(&[0.5]).unwrap();
        let error = attention_error(&reference, &candidate).unwrap();
        assert!(error.max_absolute_error < 1e-6);
        assert!(error.mean_squared_error < 1e-12);
    }

    #[test]
    fn rejects_inconsistent_attention_dimensions() {
        assert!(full_attention(&[1.0, 2.0], &[vec![1.0]], &[vec![1.0, 2.0]]).is_err());
    }

    #[test]
    fn full_attention_is_invariant_to_common_logit_offsets() {
        let query = [1.0, 0.0];
        let keys = vec![vec![-2.0, 0.5], vec![0.0, -0.5], vec![3.0, 1.0]];
        let shifted = keys
            .iter()
            .map(|key| vec![key[0] + 11.0, key[1]])
            .collect::<Vec<_>>();
        let values = vec![vec![1.0, 4.0], vec![-2.0, 3.0], vec![5.0, -1.0]];

        let original = full_attention(&query, &keys, &values).unwrap();
        let translated = full_attention(&query, &shifted, &values).unwrap();

        for (left, right) in original.iter().zip(translated) {
            assert!((left - right).abs() < 1e-6);
        }
    }

    #[test]
    fn full_attention_is_invariant_to_joint_key_value_permutation() {
        let query = [0.25, -0.75];
        let keys = vec![vec![1.0, 0.0], vec![0.0, 2.0], vec![-1.0, 1.0]];
        let values = vec![vec![2.0, 4.0], vec![-1.0, 3.0], vec![5.0, -2.0]];
        let permutation = [2, 0, 1];
        let permuted_keys = permutation
            .iter()
            .map(|index| keys[*index].clone())
            .collect::<Vec<_>>();
        let permuted_values = permutation
            .iter()
            .map(|index| values[*index].clone())
            .collect::<Vec<_>>();

        let original = full_attention(&query, &keys, &values).unwrap();
        let permuted = full_attention(&query, &permuted_keys, &permuted_values).unwrap();

        for (left, right) in original.iter().zip(permuted) {
            assert!((left - right).abs() < 1e-6);
        }
    }

    #[test]
    fn full_attention_rejects_empty_and_non_finite_inputs() {
        assert!(full_attention(&[1.0], &[], &[]).is_err());
        assert!(full_attention(&[f32::NAN], &[vec![1.0]], &[vec![2.0]]).is_err());
        assert!(full_attention(&[1.0], &[vec![1.0]], &[vec![f32::INFINITY]]).is_err());
    }

    #[test]
    fn attention_error_rejects_non_finite_and_misaligned_outputs() {
        assert!(attention_error(&[1.0], &[f32::NAN]).is_err());
        assert!(attention_error(&[1.0], &[1.0, 2.0]).is_err());
        assert!(attention_error(&[], &[]).is_err());
    }

    #[test]
    fn evaluator_rejects_zero_capacity_and_empty_workload() {
        use sgf_field::MergeWeights;

        assert!(
            evaluate_field_attention(
                &[1.0],
                &[vec![1.0]],
                &[vec![2.0]],
                0,
                MergeWeights::default()
            )
            .is_err()
        );
        assert!(evaluate_field_attention(&[1.0], &[], &[], 1, MergeWeights::default()).is_err());
    }
}
