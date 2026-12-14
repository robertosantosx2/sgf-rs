//! Bounded exact recent window and an experimental vector semantic field.
//!
//! The vector field is a clean-room approximation primitive, not a model-specific
//! attention implementation. Input vectors must be supplied by a future runtime adapter.
#![forbid(unsafe_code)]

use sgf_core::{MemoryRecord, SessionId, SgfError, TokenPosition, TokenRange};
use std::collections::VecDeque;

/// FIFO exact-source window bounded by record count and payload bytes.
#[derive(Debug)]
pub struct RecentWindow {
    max_records: usize,
    max_bytes: usize,
    bytes: usize,
    records: VecDeque<MemoryRecord>,
}

impl RecentWindow {
    /// Creates an empty window. Both limits must be positive.
    ///
    /// # Errors
    ///
    /// Returns [`SgfError::InvalidInput`] if either limit is zero.
    pub fn new(max_records: usize, max_bytes: usize) -> Result<Self, SgfError> {
        if max_records == 0 || max_bytes == 0 {
            return Err(SgfError::InvalidInput("window limits must be positive"));
        }
        Ok(Self {
            max_records,
            max_bytes,
            bytes: 0,
            records: VecDeque::new(),
        })
    }

    /// Adds a record and evicts oldest records until both limits hold.
    /// Oversized records are rejected without mutating the window.
    ///
    /// # Errors
    ///
    /// Returns [`SgfError::InvalidInput`] if the record payload exceeds the byte budget.
    pub fn push(&mut self, record: MemoryRecord) -> Result<Vec<MemoryRecord>, SgfError> {
        if record.payload.len() > self.max_bytes {
            return Err(SgfError::InvalidInput(
                "record exceeds recent-window byte budget",
            ));
        }
        let new_bytes =
            self.bytes
                .checked_add(record.payload.len())
                .ok_or(SgfError::InvalidInput(
                    "recent-window byte accounting overflow",
                ))?;
        let mut evicted = Vec::new();
        self.bytes = new_bytes;
        self.records.push_back(record);
        while self.records.len() > self.max_records || self.bytes > self.max_bytes {
            if let Some(oldest) = self.records.pop_front() {
                self.bytes -= oldest.payload.len();
                evicted.push(oldest);
            }
        }
        Ok(evicted)
    }

    /// Iterates over retained records in insertion order.
    pub fn records(&self) -> impl Iterator<Item = &MemoryRecord> {
        self.records.iter()
    }

    /// Current payload bytes, excluding allocator overhead.
    #[must_use]
    pub const fn payload_bytes(&self) -> usize {
        self.bytes
    }

    /// Whether no records are resident.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Most recent token position, if available.
    #[must_use]
    pub fn latest_position(&self) -> Option<TokenPosition> {
        self.records.back().map(|record| record.range.end())
    }
}

/// Source reference retained by an aggregated well.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Provenance {
    /// Identifier of the original source record.
    pub record_id: u64,
    /// Session that owns the source record.
    pub session: SessionId,
    /// Half-open token range covered by the source record.
    pub range: TokenRange,
}

/// One pre-position-encoding key/value observation supplied by a runtime adapter.
#[derive(Clone, Debug, PartialEq)]
pub struct TokenObservation {
    /// Key vector before positional encoding, when the model architecture uses it.
    pub key: Vec<f32>,
    /// Value vector associated with `key`.
    pub value: Vec<f32>,
    /// Absolute token position in the source session.
    pub position: TokenPosition,
    /// Exact source reference retained for audit and later recall.
    pub provenance: Provenance,
}

/// Non-negative weights for the deterministic merge-cost function.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MergeWeights {
    /// Contribution of mean-squared key-centroid distance to merge cost.
    pub key_distance: f64,
    /// Contribution of mean-squared value-centroid distance to merge cost.
    pub value_distance: f64,
    /// Contribution of the two wells' accumulated key and value dispersion.
    pub accumulated_dispersion: f64,
    /// Contribution of normalized distance between representative positions.
    pub relative_position_gap: f64,
}

impl Default for MergeWeights {
    fn default() -> Self {
        Self {
            key_distance: 1.0,
            value_distance: 0.25,
            accumulated_dispersion: 0.5,
            relative_position_gap: 0.05,
        }
    }
}

/// A resident aggregate representing one or more source observations.
#[derive(Clone, Debug, PartialEq)]
pub struct Well {
    key_centroid: Vec<f32>,
    value_centroid: Vec<f32>,
    mass: u64,
    representative_position: u64,
    key_variance: f64,
    value_variance: f64,
    provenance: Vec<Provenance>,
}

impl Well {
    /// Number of source observations represented by this well.
    #[must_use]
    pub const fn mass(&self) -> u64 {
        self.mass
    }

    /// Representative token position, computed as a mass-weighted mean.
    #[must_use]
    pub const fn representative_position(&self) -> u64 {
        self.representative_position
    }

    /// Mean squared key distance from represented observations to the centroid.
    #[must_use]
    pub const fn key_variance(&self) -> f64 {
        self.key_variance
    }

    /// Mean squared value distance from represented observations to the centroid.
    #[must_use]
    pub const fn value_variance(&self) -> f64 {
        self.value_variance
    }

    /// Key centroid in the input (pre-RoPE, if applicable) vector space.
    #[must_use]
    pub fn key_centroid(&self) -> &[f32] {
        &self.key_centroid
    }

    /// Value centroid.
    #[must_use]
    pub fn value_centroid(&self) -> &[f32] {
        &self.value_centroid
    }

    /// Original source references represented by this well.
    #[must_use]
    pub fn provenance(&self) -> &[Provenance] {
        &self.provenance
    }

    /// Query dot centroid plus log mass, the standard multiplicity correction.
    ///
    /// # Errors
    ///
    /// Returns [`SgfError::InvalidInput`] if the query dimension differs from the key
    /// dimension or any query component is not finite.
    pub fn logit(&self, query: &[f32]) -> Result<f64, SgfError> {
        if query.len() != self.key_centroid.len() {
            return Err(SgfError::InvalidInput(
                "query dimension does not match key dimension",
            ));
        }
        if query.iter().any(|value| !value.is_finite()) {
            return Err(SgfError::InvalidInput("query contains a non-finite value"));
        }
        let dot = query
            .iter()
            .zip(&self.key_centroid)
            .map(|(left, right)| f64::from(*left) * f64::from(*right))
            .sum::<f64>();
        Ok(dot + (self.mass as f64).ln())
    }
}

/// Result of a deterministic pairwise merge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MergeEvent {
    /// Observation count represented by the left well before merging.
    pub left_mass: u64,
    /// Observation count represented by the right well before merging.
    pub right_mass: u64,
    /// Total observation count represented by the merged well.
    pub merged_mass: u64,
    /// Finite heuristic merge cost evaluated before the merge; overflow saturates at `f64::MAX`.
    pub cost: f64,
}

/// Fixed-capacity vector field with auditable provenance and deterministic merges.
#[derive(Debug)]
pub struct SemanticField {
    max_slots: usize,
    key_dimension: usize,
    value_dimension: usize,
    weights: MergeWeights,
    wells: Vec<Well>,
}

impl SemanticField {
    /// Creates an empty field with fixed slot capacity and vector dimensions.
    ///
    /// # Errors
    ///
    /// Returns [`SgfError::InvalidInput`] if capacity or either vector dimension is zero,
    /// or if any merge weight is negative or non-finite.
    pub fn new(
        max_slots: usize,
        key_dimension: usize,
        value_dimension: usize,
        weights: MergeWeights,
    ) -> Result<Self, SgfError> {
        if max_slots == 0 || key_dimension == 0 || value_dimension == 0 {
            return Err(SgfError::InvalidInput(
                "field capacity and vector dimensions must be positive",
            ));
        }
        let coefficients = [
            weights.key_distance,
            weights.value_distance,
            weights.accumulated_dispersion,
            weights.relative_position_gap,
        ];
        if coefficients
            .iter()
            .any(|weight| !weight.is_finite() || *weight < 0.0)
        {
            return Err(SgfError::InvalidInput(
                "merge weights must be finite and non-negative",
            ));
        }
        Ok(Self {
            max_slots,
            key_dimension,
            value_dimension,
            weights,
            wells: Vec::new(),
        })
    }

    /// Current wells in deterministic storage order.
    #[must_use]
    pub fn wells(&self) -> &[Well] {
        &self.wells
    }

    /// Number of occupied slots.
    #[must_use]
    pub fn len(&self) -> usize {
        self.wells.len()
    }

    /// Whether the field contains no wells.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.wells.is_empty()
    }

    /// Configured resident slot capacity.
    #[must_use]
    pub const fn capacity(&self) -> usize {
        self.max_slots
    }

    /// Inserts one observation and merges the lowest-cost pair if capacity is exceeded.
    ///
    /// # Errors
    ///
    /// Returns [`SgfError::InvalidInput`] if vector dimensions do not match the field,
    /// an input component is non-finite, or the merged observation mass overflows.
    pub fn ingest(
        &mut self,
        observation: TokenObservation,
    ) -> Result<Option<MergeEvent>, SgfError> {
        if observation.key.len() != self.key_dimension
            || observation.value.len() != self.value_dimension
        {
            return Err(SgfError::InvalidInput(
                "observation vector dimension mismatch",
            ));
        }
        if observation
            .key
            .iter()
            .chain(&observation.value)
            .any(|value| !value.is_finite())
        {
            return Err(SgfError::InvalidInput(
                "observation contains a non-finite value",
            ));
        }

        // If this observation will force a merge, prove that the total represented
        // mass can be added before mutating the field. This makes merge overflow
        // a rejected operation rather than a partially applied ingest.
        if self.wells.len() == self.max_slots {
            self.wells
                .iter()
                .try_fold(1_u64, |total, well| total.checked_add(well.mass))
                .ok_or(SgfError::InvalidInput("well mass overflow"))?;
        }

        self.wells.push(Well {
            key_centroid: observation.key,
            value_centroid: observation.value,
            mass: 1,
            representative_position: observation.position.get(),
            key_variance: 0.0,
            value_variance: 0.0,
            provenance: vec![observation.provenance],
        });

        if self.wells.len() <= self.max_slots {
            return Ok(None);
        }
        let (left, right, cost) = self.lowest_cost_pair();
        let event = self.merge_pair(left, right, cost)?;
        Ok(Some(event))
    }

    /// Computes approximate attention over resident wells using stable softmax.
    /// This is a mathematical reference, not a fused or architecture-specific kernel.
    ///
    /// # Errors
    ///
    /// Returns [`SgfError::InvalidInput`] if the query dimension is wrong, a query
    /// component is non-finite, the field is empty, or normalization is not finite.
    pub fn attend(&self, query: &[f32]) -> Result<Vec<f32>, SgfError> {
        if query.len() != self.key_dimension {
            return Err(SgfError::InvalidInput(
                "query dimension does not match key dimension",
            ));
        }
        if query.iter().any(|value| !value.is_finite()) {
            return Err(SgfError::InvalidInput("query contains a non-finite value"));
        }
        if self.wells.is_empty() {
            return Err(SgfError::InvalidInput("cannot attend over an empty field"));
        }

        let logits = self
            .wells
            .iter()
            .map(|well| well.logit(query))
            .collect::<Result<Vec<_>, _>>()?;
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

        let mut output = vec![0.0_f64; self.value_dimension];
        for (well, weight) in self.wells.iter().zip(weights) {
            let normalized = weight / denominator;
            for (output_value, value) in output.iter_mut().zip(&well.value_centroid) {
                *output_value += normalized * f64::from(*value);
            }
        }
        Ok(output.into_iter().map(|value| value as f32).collect())
    }

    fn lowest_cost_pair(&self) -> (usize, usize, f64) {
        let mut best = (0, 1, f64::INFINITY);
        for left in 0..self.wells.len() {
            for right in (left + 1)..self.wells.len() {
                let cost = self.merge_cost(&self.wells[left], &self.wells[right]);
                if cost < best.2 {
                    best = (left, right, cost);
                }
            }
        }
        best
    }

    fn merge_cost(&self, left: &Well, right: &Well) -> f64 {
        let key_distance = mean_squared_distance(&left.key_centroid, &right.key_centroid);
        let value_distance = mean_squared_distance(&left.value_centroid, &right.value_centroid);
        let position_gap = left
            .representative_position
            .abs_diff(right.representative_position) as f64;
        let position_scale = 1.0
            + left
                .representative_position
                .max(right.representative_position) as f64;
        let cost = self.weights.key_distance * key_distance
            + self.weights.value_distance * value_distance
            + self.weights.accumulated_dispersion
                * (left.key_variance
                    + right.key_variance
                    + left.value_variance
                    + right.value_variance)
            + self.weights.relative_position_gap * (position_gap / position_scale);
        if cost.is_finite() { cost } else { f64::MAX }
    }

    fn merge_pair(
        &mut self,
        left_index: usize,
        right_index: usize,
        cost: f64,
    ) -> Result<MergeEvent, SgfError> {
        let left = self.wells[left_index].clone();
        let right = self.wells[right_index].clone();
        let mass = left
            .mass
            .checked_add(right.mass)
            .ok_or(SgfError::InvalidInput("well mass overflow"))?;
        let left_weight = left.mass as f64 / mass as f64;
        let right_weight = right.mass as f64 / mass as f64;

        let key_centroid = weighted_mean(
            &left.key_centroid,
            &right.key_centroid,
            left_weight,
            right_weight,
        );
        let value_centroid = weighted_mean(
            &left.value_centroid,
            &right.value_centroid,
            left_weight,
            right_weight,
        );
        let key_variance = pooled_variance(
            left.key_variance,
            right.key_variance,
            mean_squared_distance(&left.key_centroid, &right.key_centroid),
            left.mass,
            right.mass,
            mass,
        );
        let value_variance = pooled_variance(
            left.value_variance,
            right.value_variance,
            mean_squared_distance(&left.value_centroid, &right.value_centroid),
            left.mass,
            right.mass,
            mass,
        );
        let position_numerator = u128::from(left.representative_position) * u128::from(left.mass)
            + u128::from(right.representative_position) * u128::from(right.mass);
        let representative_position = (position_numerator / u128::from(mass)) as u64;

        let mut provenance = left.provenance;
        provenance.extend(right.provenance);
        provenance.sort_by_key(|source| (source.range.start().get(), source.record_id));

        self.wells[left_index] = Well {
            key_centroid,
            value_centroid,
            mass,
            representative_position,
            key_variance,
            value_variance,
            provenance,
        };
        self.wells.remove(right_index);
        Ok(MergeEvent {
            left_mass: left.mass,
            right_mass: right.mass,
            merged_mass: mass,
            cost,
        })
    }
}

fn mean_squared_distance(left: &[f32], right: &[f32]) -> f64 {
    left.iter()
        .zip(right)
        .map(|(a, b)| {
            let difference = f64::from(*a) - f64::from(*b);
            difference * difference
        })
        .sum::<f64>()
        / left.len() as f64
}

fn weighted_mean(left: &[f32], right: &[f32], left_weight: f64, right_weight: f64) -> Vec<f32> {
    left.iter()
        .zip(right)
        .map(|(a, b)| (f64::from(*a) * left_weight + f64::from(*b) * right_weight) as f32)
        .collect()
}

fn pooled_variance(
    left_variance: f64,
    right_variance: f64,
    centroid_distance: f64,
    left_mass: u64,
    right_mass: u64,
    total_mass: u64,
) -> f64 {
    let total = total_mass as f64;
    let left = left_mass as f64;
    let right = right_mass as f64;
    (left * left_variance + right * right_variance) / total
        + (left * right / (total * total)) * centroid_distance
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(record_id: u64, position: u64) -> Provenance {
        Provenance {
            record_id,
            session: SessionId::new("test-session").unwrap(),
            range: TokenRange::new(
                TokenPosition::new(position),
                TokenPosition::new(position + 1),
            )
            .unwrap(),
        }
    }

    fn observation(record_id: u64, position: u64, key: f32, value: f32) -> TokenObservation {
        TokenObservation {
            key: vec![key],
            value: vec![value],
            position: TokenPosition::new(position),
            provenance: source(record_id, position),
        }
    }

    #[test]
    fn rejects_mass_overflow_without_mutating_field() {
        let mut field = SemanticField::new(1, 1, 1, MergeWeights::default()).unwrap();
        field.ingest(observation(1, 0, 1.0, 1.0)).unwrap();
        field.wells[0].mass = u64::MAX;
        let before = field.wells[0].clone();

        let result = field.ingest(observation(2, 1, 2.0, 2.0));

        assert!(matches!(
            result,
            Err(SgfError::InvalidInput("well mass overflow"))
        ));
        assert_eq!(field.len(), 1);
        assert_eq!(field.wells[0], before);
    }

    #[test]
    fn rejects_byte_accounting_overflow_without_mutating_window() {
        let mut window = RecentWindow::new(2, usize::MAX).unwrap();
        // Exercise the arithmetic guard directly; constructing this byte count from
        // real payloads would require an impractical allocation.
        window.bytes = usize::MAX;
        let record = MemoryRecord::exact_source(
            1,
            SessionId::new("overflow").unwrap(),
            TokenRange::new(TokenPosition::new(0), TokenPosition::new(1)).unwrap(),
            vec![1],
        );
        assert!(window.push(record).is_err());
        assert!(window.records.is_empty());
        assert_eq!(window.payload_bytes(), usize::MAX);
    }

    #[test]
    fn exact_window_evicts_oldest_to_respect_both_limits() {
        let mut window = RecentWindow::new(2, 5).unwrap();
        let make_record = |id: u64, bytes: usize| {
            MemoryRecord::exact_source(
                id,
                SessionId::new("test").unwrap(),
                TokenRange::new(TokenPosition::new(id * 2), TokenPosition::new(id * 2 + 1))
                    .unwrap(),
                vec![id as u8; bytes],
            )
        };
        assert!(window.push(make_record(1, 3)).unwrap().is_empty());
        let evicted = window.push(make_record(2, 3)).unwrap();
        assert_eq!(evicted.len(), 1);
        assert_eq!(evicted[0].id, 1);
        assert_eq!(window.payload_bytes(), 3);
    }

    #[test]
    fn rejects_oversized_recent_record_without_mutation() {
        let mut window = RecentWindow::new(2, 4).unwrap();
        let record = MemoryRecord::exact_source(
            1,
            SessionId::new("test").unwrap(),
            TokenRange::new(TokenPosition::new(0), TokenPosition::new(1)).unwrap(),
            vec![0; 5],
        );
        assert!(window.push(record).is_err());
        assert!(window.is_empty());
    }

    #[test]
    fn field_merges_lowest_cost_pair_and_preserves_provenance() {
        let mut field = SemanticField::new(2, 1, 1, MergeWeights::default()).unwrap();
        assert!(
            field
                .ingest(observation(1, 10, 0.0, 1.0))
                .unwrap()
                .is_none()
        );
        assert!(
            field
                .ingest(observation(2, 11, 0.1, 3.0))
                .unwrap()
                .is_none()
        );
        let event = field.ingest(observation(3, 90, 8.0, 9.0)).unwrap().unwrap();
        assert_eq!(field.len(), 2);
        assert_eq!(event.merged_mass, 2);
        assert_eq!(field.wells().iter().map(Well::mass).sum::<u64>(), 3);
        assert!(
            field
                .wells()
                .iter()
                .any(|well| well.provenance().len() == 2)
        );
    }

    #[test]
    fn identical_keys_make_mass_corrected_attention_exact_for_the_group() {
        let mut field = SemanticField::new(1, 1, 1, MergeWeights::default()).unwrap();
        field.ingest(observation(1, 0, 2.0, 2.0)).unwrap();
        field.ingest(observation(2, 1, 2.0, 4.0)).unwrap();
        let output = field.attend(&[0.5]).unwrap();
        assert!((output[0] - 3.0).abs() < 1e-6);
        assert_eq!(field.wells()[0].mass(), 2);
        assert_eq!(field.wells()[0].key_variance(), 0.0);
    }

    #[test]
    fn long_replay_preserves_capacity_mass_provenance_and_determinism() {
        let mut left = SemanticField::new(7, 1, 1, MergeWeights::default()).unwrap();
        let mut right = SemanticField::new(7, 1, 1, MergeWeights::default()).unwrap();

        for index in 0..257_u64 {
            let key = ((index * 37) % 101) as f32 / 100.0;
            let value = ((index * 19) % 89) as f32 / 88.0;
            let left_event = left
                .ingest(observation(index + 1, index, key, value))
                .unwrap();
            let right_event = right
                .ingest(observation(index + 1, index, key, value))
                .unwrap();

            assert_eq!(left_event, right_event);
            assert_eq!(left.wells(), right.wells());
            assert!(left.len() <= left.capacity());
            assert_eq!(left.wells().iter().map(Well::mass).sum::<u64>(), index + 1);

            let provenance_count = left
                .wells()
                .iter()
                .map(|well| well.provenance().len())
                .sum::<usize>();
            assert_eq!(provenance_count, (index + 1) as usize);
            assert!(
                left.wells()
                    .iter()
                    .all(|well| well.mass() as usize == well.provenance().len())
            );
        }
    }

    #[test]
    fn merge_cost_saturates_instead_of_returning_infinity() {
        let weights = MergeWeights {
            key_distance: f64::MAX,
            value_distance: 0.0,
            accumulated_dispersion: 0.0,
            relative_position_gap: 0.0,
        };
        let mut field = SemanticField::new(1, 1, 1, weights).unwrap();
        field.ingest(observation(1, 0, -f32::MAX, 1.0)).unwrap();
        let event = field
            .ingest(observation(2, 1, f32::MAX, 2.0))
            .unwrap()
            .unwrap();

        assert_eq!(event.cost, f64::MAX);
        assert!(event.cost.is_finite());
    }

    #[test]
    fn attention_remains_finite_for_extreme_finite_vectors() {
        let mut field = SemanticField::new(2, 1, 1, MergeWeights::default()).unwrap();
        field.ingest(observation(1, 0, f32::MAX, f32::MAX)).unwrap();
        field
            .ingest(observation(2, 1, -f32::MAX, -f32::MAX))
            .unwrap();

        let output = field.attend(&[f32::MAX]).unwrap();

        assert!(output[0].is_finite());
        assert!(output[0] > 0.0);
    }

    #[test]
    fn rejects_non_finite_vectors_and_bad_dimensions() {
        let mut field = SemanticField::new(2, 1, 1, MergeWeights::default()).unwrap();
        let mut bad = observation(1, 0, f32::NAN, 1.0);
        assert!(field.ingest(bad.clone()).is_err());
        bad.key = vec![1.0, 2.0];
        assert!(field.ingest(bad).is_err());
        assert!(field.is_empty());
    }

    #[test]
    fn capacity_one_merge_preserves_weighted_centroids_and_variance() {
        let observations = [
            (0_u64, 1.0_f32, 2.0_f32),
            (1, 3.0, -1.0),
            (2, -2.0, 4.0),
            (3, 5.0, 3.0),
            (4, 0.5, -2.0),
        ];
        let mut field = SemanticField::new(1, 1, 1, MergeWeights::default()).unwrap();
        for (position, key, value) in observations {
            field
                .ingest(observation(position + 1, position, key, value))
                .unwrap();
            assert_eq!(field.len(), 1);
            assert_eq!(field.wells()[0].mass(), position + 1);
        }

        let key_mean = observations
            .iter()
            .map(|(_, key, _)| f64::from(*key))
            .sum::<f64>()
            / observations.len() as f64;
        let value_mean = observations
            .iter()
            .map(|(_, _, value)| f64::from(*value))
            .sum::<f64>()
            / observations.len() as f64;
        let key_variance = observations
            .iter()
            .map(|(_, key, _)| (f64::from(*key) - key_mean).powi(2))
            .sum::<f64>()
            / observations.len() as f64;
        let value_variance = observations
            .iter()
            .map(|(_, _, value)| (f64::from(*value) - value_mean).powi(2))
            .sum::<f64>()
            / observations.len() as f64;
        let well = &field.wells()[0];

        assert!((f64::from(well.key_centroid()[0]) - key_mean).abs() < 1e-6);
        assert!((f64::from(well.value_centroid()[0]) - value_mean).abs() < 1e-6);
        assert!((well.key_variance() - key_variance).abs() < 1e-6);
        assert!((well.value_variance() - value_variance).abs() < 1e-6);
        assert_eq!(well.provenance().len(), observations.len());
    }

    #[test]
    fn zero_cost_ties_choose_the_first_pair_deterministically() {
        let weights = MergeWeights {
            key_distance: 0.0,
            value_distance: 0.0,
            accumulated_dispersion: 0.0,
            relative_position_gap: 0.0,
        };
        let mut field = SemanticField::new(2, 1, 1, weights).unwrap();
        field.ingest(observation(1, 0, 1.0, 10.0)).unwrap();
        field.ingest(observation(2, 1, 2.0, 20.0)).unwrap();
        let event = field.ingest(observation(3, 2, 3.0, 30.0)).unwrap().unwrap();

        assert_eq!(event.left_mass, 1);
        assert_eq!(event.right_mass, 1);
        assert_eq!(event.merged_mass, 2);
        assert_eq!(event.cost, 0.0);
        assert!(field.wells().iter().any(|well| {
            well.mass() == 2
                && well
                    .provenance()
                    .iter()
                    .map(|source| source.record_id)
                    .collect::<Vec<_>>()
                    == vec![1, 2]
        }));
    }

    #[test]
    fn multidimensional_replay_preserves_mass_provenance_and_vector_shapes() {
        let mut left = SemanticField::new(4, 3, 2, MergeWeights::default()).unwrap();
        let mut right = SemanticField::new(4, 3, 2, MergeWeights::default()).unwrap();

        for index in 0..96_u64 {
            let observation = TokenObservation {
                key: vec![
                    (index % 17) as f32 / 17.0,
                    (index % 11) as f32 / 11.0,
                    (index % 7) as f32 / 7.0,
                ],
                value: vec![(index % 13) as f32 / 13.0, (index % 5) as f32 / 5.0],
                position: TokenPosition::new(index),
                provenance: source(index + 1, index),
            };

            let left_event = left.ingest(observation.clone()).unwrap();
            let right_event = right.ingest(observation).unwrap();

            assert_eq!(left_event, right_event);
            assert_eq!(left.wells(), right.wells());
            assert!(left.len() <= left.capacity());
            assert_eq!(left.wells().iter().map(Well::mass).sum::<u64>(), index + 1);
            assert_eq!(
                left.wells()
                    .iter()
                    .map(|well| well.provenance().len())
                    .sum::<usize>(),
                (index + 1) as usize
            );
            assert!(left.wells().iter().all(|well| {
                well.key_centroid().len() == 3
                    && well.value_centroid().len() == 2
                    && well.key_centroid().iter().all(|value| value.is_finite())
                    && well.value_centroid().iter().all(|value| value.is_finite())
                    && well.mass() as usize == well.provenance().len()
            }));
        }
    }

    #[test]
    fn repeated_extreme_merges_keep_centroids_and_variances_finite() {
        let values = [
            -f32::MAX,
            -f32::MAX / 2.0,
            0.0,
            f32::MAX / 2.0,
            f32::MAX,
        ];
        let mut field = SemanticField::new(1, 1, 1, MergeWeights::default()).unwrap();

        for (index, value) in values.into_iter().enumerate() {
            field
                .ingest(observation(index as u64 + 1, index as u64, value, value))
                .unwrap();

            let well = &field.wells()[0];
            assert_eq!(well.mass(), index as u64 + 1);
            assert!(well.key_centroid()[0].is_finite());
            assert!(well.value_centroid()[0].is_finite());
            assert!(well.key_variance().is_finite());
            assert!(well.value_variance().is_finite());
            assert!(well.key_variance() >= 0.0);
            assert!(well.value_variance() >= 0.0);
        }

        let expected_mean = values.iter().map(|value| f64::from(*value)).sum::<f64>()
            / values.len() as f64;
        let actual_mean = f64::from(field.wells()[0].key_centroid()[0]);
        assert!((actual_mean - expected_mean).abs() <= f64::from(f32::MAX) * 1e-6);
        assert_eq!(field.wells()[0].provenance().len(), values.len());
        assert!(field.attend(&[f32::MAX]).unwrap()[0].is_finite());
    }

}
