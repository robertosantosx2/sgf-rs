//! Deterministic composition of CoRE lifecycle validation and tiered policy replay.
//!
//! The simulator receives explicit request placement metadata. LogicalBlockId values remain
//! intact in a replay-local injective map; assigned u64 values are simulator surrogates only.
//! No production cache key, tensor, allocator, or physical transfer is represented.

use std::collections::{BTreeMap, BTreeSet};

use sgf_cache::{EventReplayError, EventReplayMetrics, RuntimeEvent, RuntimeEventProcessor};

use crate::tiered::{TieredCache, TieredConfig, TieredMetrics};

/// Explicit placement metadata for one observed prompt.
///
/// CoRE's PromptObserved event intentionally has no serving-instance or wall-clock field.
/// The replay caller must supply those facts rather than infer them from unrelated events.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PromptPlacement {
    /// Exact session identifier from PromptObserved.
    pub session_id: String,
    /// Exact engine request sequence from PromptObserved.
    pub request_sequence: u64,
    /// Synthetic serving-instance index used only by TieredCache.
    pub instance: u32,
    /// Synthetic monotonic timestamp used only by APP policy replay.
    pub monotonic_ms: u64,
}

/// Input to one paired CoRE + tiered replay.
#[derive(Clone, Debug)]
pub struct CoreTieredReplayInput {
    /// Authoritative ordered CoRE event stream.
    pub events: Vec<sgf_cache::EventEnvelope>,
    /// Explicit placement for every PromptObserved event.
    pub placements: Vec<PromptPlacement>,
    /// Abstract tier capacities and cost units.
    pub config: TieredConfig,
}

/// Results from identical prompt streams under baseline LRU and APP.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CoreTieredReplayMetrics {
    /// CoRE lifecycle validation counters.
    pub core: EventReplayMetrics,
    /// Baseline local-LRU policy counters.
    pub lru: TieredMetrics,
    /// Adaptive Prefix Portfolio policy counters.
    pub app: TieredMetrics,
    /// Number of distinct exact logical identities mapped for this replay.
    pub mapped_logical_blocks: usize,
}

/// Failures in the composed replay input or either deterministic model.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CoreTieredReplayError {
    /// A PromptObserved event has no explicit placement.
    MissingPlacement {
        session_id: String,
        request_sequence: u64,
    },
    /// Two placement records describe the same prompt.
    DuplicatePlacement {
        session_id: String,
        request_sequence: u64,
    },
    /// A supplied placement does not correspond to a prompt event.
    UnusedPlacement {
        session_id: String,
        request_sequence: u64,
    },
    /// Synthetic replay identity space was exhausted.
    IdentitySpaceExhausted,
    /// Synthetic APP session identity space was exhausted.
    SessionSpaceExhausted,
    /// CoRE rejected an event or lifecycle transition.
    Core(EventReplayError),
    /// APP rejected request ordering.
    Tiered(crate::tiered::TieredAccessError),
}

impl std::fmt::Display for CoreTieredReplayError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{self:?}")
    }
}

impl std::error::Error for CoreTieredReplayError {}

/// Replays CoRE lifecycle events and identical prompt placements through LRU and APP.
///
/// The mapping from 256-bit LogicalBlockId to the tiered simulator's u64 identity is
/// deterministic, injective, and scoped to this call. It is never exported as a durable
/// identity. The two policy caches receive the same prompt order, instances and session IDs.
///
/// # Errors
///
/// Returns an error for invalid CoRE events, missing/duplicate/unused placement metadata,
/// or invalid APP request ordering.
pub fn replay_core_with_tiered(
    input: &CoreTieredReplayInput,
) -> Result<CoreTieredReplayMetrics, CoreTieredReplayError> {
    let mut placements = BTreeMap::new();
    for placement in &input.placements {
        let key = (placement.session_id.clone(), placement.request_sequence);
        if placements.insert(key.clone(), placement).is_some() {
            return Err(CoreTieredReplayError::DuplicatePlacement {
                session_id: key.0,
                request_sequence: key.1,
            });
        }
    }

    let mut identities = BTreeSet::new();
    for envelope in &input.events {
        if let RuntimeEvent::PromptObserved { blocks, .. } = &envelope.event {
            identities.extend(blocks.iter().copied());
        }
    }
    let mut block_ids = BTreeMap::new();
    for (index, identity) in identities.into_iter().enumerate() {
        let surrogate = u64::try_from(index)
            .ok()
            .and_then(|value| value.checked_add(1))
            .ok_or(CoreTieredReplayError::IdentitySpaceExhausted)?;
        block_ids.insert(identity, surrogate);
    }

    let mut processor = RuntimeEventProcessor::default();
    let mut lru = TieredCache::new(input.config);
    let mut app = TieredCache::new(input.config);
    let mut sessions = BTreeMap::<String, u64>::new();
    let mut used_placements = BTreeSet::new();

    for envelope in &input.events {
        let prompt = match &envelope.event {
            RuntimeEvent::PromptObserved {
                session_id,
                request_sequence,
                blocks,
            } => {
                let key = (session_id.clone(), *request_sequence);
                let placement = placements.get(&key).ok_or_else(|| {
                    CoreTieredReplayError::MissingPlacement {
                        session_id: session_id.clone(),
                        request_sequence: *request_sequence,
                    }
                })?;
                Some((
                    key,
                    session_id,
                    *request_sequence,
                    blocks,
                    (**placement).clone(),
                ))
            }
            _ => None,
        };

        processor
            .apply(envelope)
            .map_err(CoreTieredReplayError::Core)?;

        if let Some((key, session_id, request_sequence, blocks, placement)) = prompt {
            used_placements.insert(key);
            let session = if let Some(existing) = sessions.get(session_id) {
                *existing
            } else {
                let next = u64::try_from(sessions.len())
                    .ok()
                    .and_then(|value| value.checked_add(1))
                    .ok_or(CoreTieredReplayError::SessionSpaceExhausted)?;
                sessions.insert(session_id.clone(), next);
                next
            };
            let prompt = blocks
                .iter()
                .map(|block| block_ids[block])
                .collect::<Vec<_>>();
            lru.access(placement.instance, &prompt);
            app.access_agentic_ordered(
                placement.instance,
                session,
                request_sequence,
                placement.monotonic_ms,
                &prompt,
            )
            .map_err(CoreTieredReplayError::Tiered)?;
        }
    }

    for (session_id, request_sequence) in placements.keys() {
        if !used_placements.contains(&(session_id.clone(), *request_sequence)) {
            return Err(CoreTieredReplayError::UnusedPlacement {
                session_id: session_id.clone(),
                request_sequence: *request_sequence,
            });
        }
    }

    Ok(CoreTieredReplayMetrics {
        core: processor.metrics(),
        lru: lru.metrics(),
        app: app.metrics(),
        mapped_logical_blocks: block_ids.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_replay::synthetic_transfer_trace;

    fn config() -> TieredConfig {
        TieredConfig {
            local_capacity_blocks: 2,
            host_capacity_blocks: 8,
            peer_cost: 3,
            host_cost: 8,
            recompute_cost: 20,
        }
    }

    fn placement(session_id: &str, request_sequence: u64, instance: u32) -> PromptPlacement {
        PromptPlacement {
            session_id: session_id.into(),
            request_sequence,
            instance,
            monotonic_ms: request_sequence * 100,
        }
    }

    #[test]
    fn replays_identical_prompt_stream_through_core_lru_and_app() {
        let trace = synthetic_transfer_trace();
        let placements = vec![placement("session-1", 1, 0)];
        let metrics = replay_core_with_tiered(&CoreTieredReplayInput {
            events: trace.events,
            placements,
            config: config(),
        })
        .unwrap();

        assert_eq!(metrics.core.events, 11);
        assert_eq!(metrics.core.transfers_committed, 1);
        assert_eq!(metrics.lru.requests, 1);
        assert_eq!(metrics.app.requests, 1);
        assert_eq!(metrics.lru.misses, metrics.app.misses);
        assert_eq!(metrics.mapped_logical_blocks, 1);
    }

    #[test]
    fn requires_explicit_placement_for_every_prompt() {
        let trace = synthetic_transfer_trace();
        assert!(matches!(
            replay_core_with_tiered(&CoreTieredReplayInput {
                events: trace.events,
                placements: Vec::new(),
                config: config(),
            }),
            Err(CoreTieredReplayError::MissingPlacement { .. })
        ));
    }

    #[test]
    fn rejects_duplicate_and_unused_placement_records() {
        let trace = synthetic_transfer_trace();
        let duplicate = placement("session-1", 1, 0);
        assert!(matches!(
            replay_core_with_tiered(&CoreTieredReplayInput {
                events: trace.events.clone(),
                placements: vec![duplicate.clone(), duplicate],
                config: config(),
            }),
            Err(CoreTieredReplayError::DuplicatePlacement { .. })
        ));
        let mut events = trace.events;
        events.retain(|event| !matches!(&event.event, RuntimeEvent::PromptObserved { .. }));
        assert!(matches!(
            replay_core_with_tiered(&CoreTieredReplayInput {
                events,
                placements: vec![placement("other-session", 1, 0)],
                config: config(),
            }),
            Err(CoreTieredReplayError::UnusedPlacement { .. })
        ));
    }

    #[test]
    fn invalid_core_event_prevents_policy_replay_success() {
        let mut trace = synthetic_transfer_trace();
        trace.events[2].sequence = 2;
        assert!(matches!(
            replay_core_with_tiered(&CoreTieredReplayInput {
                events: trace.events,
                placements: vec![placement("session-1", 1, 0)],
                config: config(),
            }),
            Err(CoreTieredReplayError::Core(_))
        ));
    }
    #[test]
    fn promotes_peer_copy_when_same_prefix_moves_to_another_instance() {
        let mut trace = synthetic_transfer_trace();
        let RuntimeEvent::PromptObserved {
            session_id, blocks, ..
        } = trace.events[2].event.clone()
        else {
            unreachable!()
        };
        for event in trace.events.iter_mut().skip(3) {
            event.sequence += 1;
        }
        trace.events.insert(
            3,
            sgf_cache::EventEnvelope::new(
                4,
                9,
                RuntimeEvent::PromptObserved {
                    session_id,
                    request_sequence: 2,
                    blocks,
                },
            ),
        );
        let metrics = replay_core_with_tiered(&CoreTieredReplayInput {
            events: trace.events,
            placements: vec![placement("session-1", 1, 0), placement("session-1", 2, 1)],
            config: config(),
        })
        .unwrap();

        assert_eq!(metrics.lru.requests, 2);
        assert_eq!(metrics.app.requests, 2);
        assert!(metrics.lru.peer_hits > 0);
        assert!(metrics.app.peer_hits > 0);
        assert!(metrics.app.peer_promotions > 0);
    }

    #[test]
    fn promotes_host_copy_after_local_capacity_pressure() {
        let mut trace = synthetic_transfer_trace();
        let RuntimeEvent::PromptObserved {
            session_id, blocks, ..
        } = trace.events[2].event.clone()
        else {
            unreachable!()
        };
        let second_block = sgf_cache::LogicalBlockId {
            namespace: blocks[0].namespace,
            prefix_digest: sgf_cache::Digest([3; 32]),
        };
        trace.events[2].event = RuntimeEvent::PromptObserved {
            session_id: session_id.clone(),
            request_sequence: 1,
            blocks: vec![blocks[0], second_block],
        };
        for event in trace.events.iter_mut().skip(3) {
            event.sequence += 1;
        }
        trace.events.insert(
            3,
            sgf_cache::EventEnvelope::new(
                4,
                9,
                RuntimeEvent::PromptObserved {
                    session_id,
                    request_sequence: 2,
                    blocks: vec![blocks[0]],
                },
            ),
        );
        let metrics = replay_core_with_tiered(&CoreTieredReplayInput {
            events: trace.events,
            placements: vec![placement("session-1", 1, 0), placement("session-1", 2, 0)],
            config: TieredConfig {
                local_capacity_blocks: 1,
                host_capacity_blocks: 8,
                peer_cost: 3,
                host_cost: 8,
                recompute_cost: 20,
            },
        })
        .unwrap();

        assert!(metrics.lru.host_hits > 0);
        assert!(metrics.app.host_hits > 0);
        assert!(metrics.app.host_promotions > 0);
        assert_eq!(metrics.mapped_logical_blocks, 2);
    }

    #[test]
    fn preserves_distinct_full_width_logical_block_identities() {
        let mut trace = synthetic_transfer_trace();
        let RuntimeEvent::PromptObserved {
            session_id, blocks, ..
        } = trace.events[2].event.clone()
        else {
            unreachable!()
        };
        let distinct = sgf_cache::LogicalBlockId {
            namespace: sgf_cache::NamespaceDigest(sgf_cache::Digest([0xff; 32])),
            prefix_digest: sgf_cache::Digest([0x00; 32]),
        };
        assert_ne!(blocks[0], distinct);
        trace.events[2].event = RuntimeEvent::PromptObserved {
            session_id,
            request_sequence: 1,
            blocks: vec![blocks[0], distinct],
        };

        let metrics = replay_core_with_tiered(&CoreTieredReplayInput {
            events: trace.events,
            placements: vec![placement("session-1", 1, 0)],
            config: config(),
        })
        .unwrap();

        assert_eq!(metrics.mapped_logical_blocks, 2);
        assert_eq!(metrics.lru.requests, 1);
        assert_eq!(metrics.app.requests, 1);
    }

    #[test]
    fn runtime_shutdown_fails_closed_while_transfer_and_pin_are_live() {
        let mut trace = synthetic_transfer_trace();
        trace.events.truncate(6);
        trace.events.push(sgf_cache::EventEnvelope::new(
            7,
            9,
            RuntimeEvent::RuntimeStopped,
        ));
        assert!(matches!(
            replay_core_with_tiered(&CoreTieredReplayInput {
                events: trace.events,
                placements: vec![placement("session-1", 1, 0)],
                config: config(),
            }),
            Err(CoreTieredReplayError::Core(EventReplayError::RuntimeBusy))
        ));
    }

    #[test]
    fn replays_multiple_ordered_prompts_for_one_session() {
        let mut trace = synthetic_transfer_trace();
        let mut second_prompt = trace.events[2].clone();
        second_prompt.sequence = 4;
        if let RuntimeEvent::PromptObserved {
            request_sequence, ..
        } = &mut second_prompt.event
        {
            *request_sequence = 2;
        } else {
            unreachable!();
        }
        for event in trace.events.iter_mut().skip(3) {
            event.sequence += 1;
        }
        trace.events.insert(3, second_prompt);

        let metrics = replay_core_with_tiered(&CoreTieredReplayInput {
            events: trace.events,
            placements: vec![
                placement("session-1", 1, 0),
                placement("session-1", 2, 0),
            ],
            config: config(),
        })
        .unwrap();

        assert_eq!(metrics.core.prompts, 2);
        assert_eq!(metrics.lru.requests, 2);
        assert_eq!(metrics.app.requests, 2);
        assert_eq!(metrics.lru.local_hits, 1);
        assert_eq!(metrics.app.local_hits, 1);
    }

    #[test]
    fn preserves_many_distinct_full_width_logical_identities() {
        let mut trace = synthetic_transfer_trace();
        let RuntimeEvent::PromptObserved {
            session_id, blocks, ..
        } = trace.events[2].event.clone()
        else {
            unreachable!()
        };

        let mut identities = vec![blocks[0]];
        for value in 10_u8..=138 {
            identities.push(sgf_cache::LogicalBlockId {
                namespace: sgf_cache::NamespaceDigest(sgf_cache::Digest([value; 32])),
                prefix_digest: sgf_cache::Digest([value.wrapping_add(1); 32]),
            });
        }
        trace.events[2].event = RuntimeEvent::PromptObserved {
            session_id,
            request_sequence: 1,
            blocks: identities.clone(),
        };

        let metrics = replay_core_with_tiered(&CoreTieredReplayInput {
            events: trace.events,
            placements: vec![placement("session-1", 1, 0)],
            config: config(),
        })
        .unwrap();

        assert_eq!(metrics.mapped_logical_blocks, identities.len());
        assert_eq!(metrics.lru.requests, 1);
        assert_eq!(metrics.app.requests, 1);
    }

}
