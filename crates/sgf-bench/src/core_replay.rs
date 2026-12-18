//! Synthetic engine-event trace replayed through the CoRE directory contract.
//!
//! Logical identities in this module are deterministic fixtures, not production digests.
//! The replay measures event ordering and directory invariants, not physical transfer cost.

use sgf_cache::{
    CompatibilityManifest, Digest, EventEnvelope, EventReplayError, EventReplayMetrics,
    LogicalBlockId, NamespaceDigest, Parallelism, ReplicaLocation, RuntimeEvent,
    RuntimeEventProcessor,
};

/// An ordered synthetic CoRE event stream.
#[non_exhaustive]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CoreReplayTrace {
    /// Events in engine emission order.
    pub events: Vec<EventEnvelope>,
}

impl CoreReplayTrace {
    /// Creates a trace from ordered engine events.
    #[must_use]
    pub fn new(events: Vec<EventEnvelope>) -> Self {
        Self { events }
    }

    /// Replays the trace against a fresh in-memory CoRE event processor.
    ///
    /// # Errors
    ///
    /// Returns the first event validation or directory transition error.
    pub fn replay(&self) -> Result<EventReplayMetrics, EventReplayError> {
        let mut processor = RuntimeEventProcessor::default();
        for event in &self.events {
            processor.apply(event)?;
        }
        Ok(processor.metrics())
    }
}

/// Creates a deterministic trace for a verified host-to-HBM promotion and source reclamation.
///
/// The trace publishes the destination before releasing the source pin, then reports
/// engine-confirmed source eviction. All block IDs and locations are synthetic fixtures.
#[must_use]
pub fn synthetic_transfer_trace() -> CoreReplayTrace {
    let generation = 9;
    let block = LogicalBlockId {
        namespace: NamespaceDigest(Digest([1; 32])),
        prefix_digest: Digest([2; 32]),
    };
    let source = ReplicaLocation::Host {
        object: 7,
        generation,
    };
    let destination = ReplicaLocation::InstanceHbm {
        instance: 0,
        allocation: 8,
        generation,
    };
    let manifest = CompatibilityManifest {
        engine: "synthetic-engine".into(),
        runtime_abi: "sgf-event-v1".into(),
        runtime_build: "fixture-build".into(),
        model_fingerprint: "fixture-model".into(),
        model_config_fingerprint: "fixture-config".into(),
        tokenizer_fingerprint: "fixture-tokenizer".into(),
        template_fingerprint: "fixture-template".into(),
        execution_fingerprint: "fixture-execution".into(),
        layer_layout_fingerprint: "fixture-layout".into(),
        kv_dtype: "bf16".into(),
        kv_layout: "paged".into(),
        kv_strides: vec![1],
        block_tokens: 16,
        head_geometry_fingerprint: "fixture-heads".into(),
        rope_fingerprint: "fixture-rope".into(),
        attention_semantics_fingerprint: "causal".into(),
        multimodal_fingerprint: "none".into(),
        backend_fingerprint: "synthetic".into(),
        tenant_scope: "fixture-tenant".into(),
        arena_generation: generation,
        parallelism: Parallelism {
            tensor: 1,
            pipeline: 1,
            data: 1,
            tensor_rank: 0,
            pipeline_rank: 0,
            data_rank: 0,
        },
    };

    let events = vec![
        EventEnvelope::new(1, generation, RuntimeEvent::RuntimeStarted { manifest }),
        envelope(
            2,
            generation,
            RuntimeEvent::SessionOpened {
                session_id: "session-1".into(),
            },
        ),
        envelope(
            3,
            generation,
            RuntimeEvent::PromptObserved {
                session_id: "session-1".into(),
                request_sequence: 1,
                blocks: vec![block],
            },
        ),
        envelope(
            4,
            generation,
            RuntimeEvent::ReplicaPublished {
                block,
                location: source.clone(),
            },
        ),
        envelope(
            5,
            generation,
            RuntimeEvent::PinAcquired {
                block,
                location: source.clone(),
            },
        ),
        envelope(
            6,
            generation,
            RuntimeEvent::TransferStarted {
                transfer_id: 1,
                block,
                source: source.clone(),
                destination: destination.clone(),
                generation,
            },
        ),
        envelope(
            7,
            generation,
            RuntimeEvent::TransferCommitted {
                transfer_id: 1,
                observed_generation: generation,
            },
        ),
        envelope(
            8,
            generation,
            RuntimeEvent::PinReleased {
                block,
                location: source.clone(),
            },
        ),
        envelope(
            9,
            generation,
            RuntimeEvent::EvictionProposed {
                block,
                location: source.clone(),
            },
        ),
        envelope(
            10,
            generation,
            RuntimeEvent::EvictionCommitted {
                block,
                location: source,
            },
        ),
        envelope(
            11,
            generation,
            RuntimeEvent::SessionClosed {
                session_id: "session-1".into(),
            },
        ),
    ];
    CoreReplayTrace::new(events)
}

fn envelope(sequence: u64, generation: u64, event: RuntimeEvent) -> EventEnvelope {
    EventEnvelope::new(sequence, generation, event)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_trace_commits_destination_before_source_eviction() {
        let metrics = synthetic_transfer_trace().replay().unwrap();

        assert_eq!(metrics.events, 11);
        assert_eq!(metrics.prompts, 1);
        assert_eq!(metrics.transfers_started, 1);
        assert_eq!(metrics.transfers_committed, 1);
        assert_eq!(metrics.transfers_aborted, 0);
        assert_eq!(metrics.eviction_proposals, 1);
        assert_eq!(metrics.evictions_committed, 1);
        assert_eq!(metrics.logical_blocks, 1);
        assert_eq!(metrics.active_sessions, 0);
        assert_eq!(metrics.active_transfers, 0);
        assert_eq!(metrics.active_pins, 0);
    }

    #[test]
    fn replay_fails_closed_on_duplicate_event_sequence() {
        let mut trace = synthetic_transfer_trace();
        trace.events[2].sequence = 2;

        assert_eq!(
            trace.replay(),
            Err(EventReplayError::InvalidEnvelope(
                sgf_cache::EventError::NonMonotonicSequence
            ))
        );
    }

    #[test]
    fn aborted_transfer_preserves_source_and_never_counts_a_commit() {
        let mut trace = synthetic_transfer_trace();
        trace.events.truncate(8);
        trace.events[6].event = RuntimeEvent::TransferAborted { transfer_id: 1 };
        trace.events.push(envelope(
            9,
            9,
            RuntimeEvent::SessionClosed {
                session_id: "session-1".into(),
            },
        ));

        let metrics = trace.replay().unwrap();

        assert_eq!(metrics.events, 9);
        assert_eq!(metrics.transfers_started, 1);
        assert_eq!(metrics.transfers_committed, 0);
        assert_eq!(metrics.transfers_aborted, 1);
        assert_eq!(metrics.evictions_committed, 0);
        assert_eq!(metrics.logical_blocks, 1);
        assert_eq!(metrics.active_sessions, 0);
        assert_eq!(metrics.active_transfers, 0);
        assert_eq!(metrics.active_pins, 0);
    }
    #[test]
    fn replay_rejects_transfer_to_an_already_published_destination() {
        let trace = synthetic_transfer_trace();
        let mut processor = RuntimeEventProcessor::new();
        for event in trace.events.iter().take(5) {
            processor.apply(event).unwrap();
        }

        let RuntimeEvent::TransferStarted {
            block,
            source,
            destination,
            generation,
            ..
        } = trace.events[5].event.clone()
        else {
            unreachable!()
        };
        processor
            .apply(&EventEnvelope::new(
                6,
                generation,
                RuntimeEvent::ReplicaPublished {
                    block,
                    location: destination.clone(),
                },
            ))
            .unwrap();
        assert_eq!(
            processor.apply(&EventEnvelope::new(
                7,
                generation,
                RuntimeEvent::TransferStarted {
                    transfer_id: 2,
                    block,
                    source,
                    destination,
                    generation,
                },
            )),
            Err(sgf_cache::EventReplayError::TransferRejected)
        );
        assert_eq!(processor.metrics().transfers_started, 0);
    }

    #[test]
    fn failed_transfer_commit_does_not_advance_replay_cursor_or_commit_metrics() {
        let trace = synthetic_transfer_trace();
        let mut processor = RuntimeEventProcessor::new();
        for event in trace.events.iter().take(6) {
            processor.apply(event).unwrap();
        }

        let generation = trace.events[0].arena_generation;
        let error = processor.apply(&EventEnvelope::new(
            7,
            generation,
            RuntimeEvent::TransferCommitted {
                transfer_id: 1,
                observed_generation: generation + 1,
            },
        ));

        assert_eq!(error, Err(EventReplayError::TransferRejected));
        assert_eq!(processor.last_sequence(), 6);
        assert_eq!(processor.metrics().transfers_started, 1);
        assert_eq!(processor.metrics().transfers_committed, 0);
        assert_eq!(processor.metrics().active_transfers, 1);
    }

    #[test]
    fn source_pin_must_remain_held_until_destination_commit() {
        let trace = synthetic_transfer_trace();
        let mut processor = RuntimeEventProcessor::new();
        for event in trace.events.iter().take(6) {
            processor.apply(event).unwrap();
        }

        let RuntimeEvent::PinReleased { block, location } = trace.events[7].event.clone() else {
            unreachable!()
        };
        let generation = trace.events[0].arena_generation;
        processor
            .apply(&EventEnvelope::new(
                7,
                generation,
                RuntimeEvent::PinReleased { block, location },
            ))
            .unwrap();

        assert_eq!(
            processor.apply(&EventEnvelope::new(
                8,
                generation,
                RuntimeEvent::TransferCommitted {
                    transfer_id: 1,
                    observed_generation: generation,
                },
            )),
            Err(EventReplayError::TransferRejected)
        );
        assert_eq!(processor.last_sequence(), 7);
        assert_eq!(processor.metrics().transfers_committed, 0);
        assert_eq!(processor.metrics().active_transfers, 1);
        assert_eq!(processor.metrics().active_pins, 0);
    }
}
