//! Read-only projection of authoritative CoRE replica snapshots for APP consumers.
//!
//! This module does not mutate TieredCache or claim that a physical transfer occurred.
//! It exposes exact, generation-scoped replica identities observed after CoRE validation.

use std::collections::BTreeSet;

use sgf_cache::{LogicalBlockId, ReplicaLocation, RuntimeEventProcessor};

/// One confirmed physical replica observed in the CoRE directory.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CoreReplicaObservation {
    /// Exact logical block identity, including compatibility namespace.
    pub block: LogicalBlockId,
    /// Exact physical replica identity and its allocation generation.
    pub location: ReplicaLocation,
    /// Active CoRE arena generation at observation time.
    pub arena_generation: u64,
    /// Latest successfully applied CoRE event sequence at capture time.
    pub observed_at_sequence: u64,
}

/// A point-in-time, deterministic view of selected CoRE logical blocks.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CoreResidencySnapshot {
    /// Active arena generation.
    pub arena_generation: u64,
    /// Last successfully applied CoRE event sequence represented by this view.
    pub observed_at_sequence: u64,
    /// Logical blocks fully covered by this snapshot, including blocks with no replicas.
    ///
    /// Sorted and deduplicated so consumers can safely reconcile absence only within
    /// this explicitly observed set.
    pub observed_blocks: Vec<LogicalBlockId>,
    /// Confirmed replicas, ordered by logical block and physical location.
    pub replicas: Vec<CoreReplicaObservation>,
}

/// Failure to construct a CoRE-to-APP observation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CoreResidencyObservationError {
    /// The CoRE processor has not accepted RuntimeStarted.
    RuntimeNotStarted,
}

impl std::fmt::Display for CoreResidencyObservationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RuntimeNotStarted => formatter.write_str("CoRE runtime is not started"),
        }
    }
}

impl std::error::Error for CoreResidencyObservationError {}

impl CoreResidencySnapshot {
    /// Captures exact confirmed replicas for the requested logical blocks.
    ///
    /// The sequence is read from CoRE itself, so callers cannot label a snapshot with
    /// an event that was never successfully applied. This is a read-only projection:
    /// it performs no APP allocation, eviction, or transfer.
    ///
    /// # Errors
    ///
    /// Returns an error when CoRE has not started.
    pub fn capture(
        processor: &RuntimeEventProcessor,
        blocks: &[LogicalBlockId],
    ) -> Result<Self, CoreResidencyObservationError> {
        let arena_generation = processor
            .generation()
            .ok_or(CoreResidencyObservationError::RuntimeNotStarted)?;
        let observed_at_sequence = processor.last_sequence();
        let observed_blocks = blocks
            .iter()
            .copied()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let mut replicas = Vec::new();
        for block in &observed_blocks {
            replicas.extend(processor.replicas_for(block).into_iter().map(|location| {
                CoreReplicaObservation {
                    block: *block,
                    location,
                    arena_generation,
                    observed_at_sequence,
                }
            }));
        }
        replicas.sort_by(|left, right| {
            left.block
                .cmp(&right.block)
                .then_with(|| left.location.cmp(&right.location))
        });
        Ok(Self {
            arena_generation,
            observed_at_sequence,
            observed_blocks,
            replicas,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sgf_cache::{
        CompatibilityManifest, Digest, EventEnvelope, NamespaceDigest, Parallelism, RuntimeEvent,
    };

    fn manifest() -> CompatibilityManifest {
        CompatibilityManifest {
            engine: "test-engine".into(),
            runtime_abi: "event-v1".into(),
            runtime_build: "build-1".into(),
            model_fingerprint: "model".into(),
            model_config_fingerprint: "config".into(),
            tokenizer_fingerprint: "tokenizer".into(),
            template_fingerprint: "template".into(),
            execution_fingerprint: "default".into(),
            layer_layout_fingerprint: "layers".into(),
            kv_dtype: "bf16".into(),
            kv_layout: "paged".into(),
            kv_strides: vec![1],
            block_tokens: 16,
            head_geometry_fingerprint: "gqa".into(),
            rope_fingerprint: "rope".into(),
            attention_semantics_fingerprint: "causal".into(),
            multimodal_fingerprint: "none".into(),
            backend_fingerprint: "cpu".into(),
            tenant_scope: "tenant-a".into(),
            arena_generation: 9,
            parallelism: Parallelism {
                tensor: 1,
                pipeline: 1,
                data: 1,
                tensor_rank: 0,
                pipeline_rank: 0,
                data_rank: 0,
            },
        }
    }

    fn block() -> LogicalBlockId {
        LogicalBlockId {
            namespace: NamespaceDigest(Digest([1; 32])),
            prefix_digest: Digest([2; 32]),
        }
    }

    #[test]
    fn capture_rejects_an_unstarted_runtime() {
        let processor = RuntimeEventProcessor::new();
        assert_eq!(
            CoreResidencySnapshot::capture(&processor, &[block()]),
            Err(CoreResidencyObservationError::RuntimeNotStarted)
        );
    }

    #[test]
    fn capture_uses_latest_successfully_applied_event_sequence() {
        let mut processor = RuntimeEventProcessor::new();
        processor
            .apply(&EventEnvelope::new(
                1,
                9,
                RuntimeEvent::RuntimeStarted {
                    manifest: manifest(),
                },
            ))
            .expect("runtime starts");

        let initial = CoreResidencySnapshot::capture(&processor, &[block(), block()])
            .expect("started runtime can be observed");
        assert_eq!(initial.arena_generation, 9);
        assert_eq!(initial.observed_at_sequence, 1);
        assert_eq!(initial.observed_blocks, vec![block()]);
        assert!(initial.replicas.is_empty());

        let invalid = processor.apply(&EventEnvelope::new(1, 9, RuntimeEvent::RuntimeStopped));
        assert!(invalid.is_err());
        let after_rejection = CoreResidencySnapshot::capture(&processor, &[block(), block()])
            .expect("runtime remains observable after rejected event");
        assert_eq!(after_rejection.observed_at_sequence, 1);
        assert_eq!(after_rejection.observed_blocks, vec![block()]);
    }
}
