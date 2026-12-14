//! Deterministic event simulator for exact-prefix cache residency policies.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};

/// One request in a deterministic, globally ordered multi-instance trace.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TraceRequest {
    /// Monotonic request sequence number.
    pub sequence: u64,
    /// Serving instance receiving the request.
    pub instance: u32,
    /// Session/trajectory identifier.
    pub session: u64,
    /// Canonical exact block identities in prompt order.
    pub blocks: Vec<u64>,
}

/// Per-policy counters emitted by a trace replay.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ReplayMetrics {
    /// Number of requests replayed.
    pub requests: u64,
    /// Number of leading prompt blocks found resident at request arrival.
    pub prefix_hit_blocks: u64,
    /// Number of prompt blocks recomputed after the first missing block.
    pub recomputed_blocks: u64,
    /// Number of physical cache insertions that evicted a resident block.
    pub evictions: u64,
    /// Number of requests whose complete prompt prefix was resident.
    pub full_prefix_hits: u64,
}

/// Cache policy used by the abstract simulator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResidencyPolicy {
    /// Independent per-instance LRU caches; same block may consume capacity repeatedly.
    PerInstanceLru,
    /// One global logical residency pool shared by all instances.
    CoordinatedGlobal,
}

#[derive(Clone, Copy, Debug)]
struct Resident {
    last_use: u64,
}

/// Replays a trace against an abstract block-capacity budget.
///
/// The coordinated policy models a single logical copy and directory reachability. It does
/// not model transfer latency, host tier, pinning, concurrency, or physical tensor bytes.
pub fn replay_trace(
    trace: &[TraceRequest],
    capacity_per_instance: usize,
    instance_count: u32,
    policy: ResidencyPolicy,
) -> ReplayMetrics {
    let mut metrics = ReplayMetrics::default();
    let mut global = BTreeMap::<u64, Resident>::new();
    let mut local = BTreeMap::<u32, BTreeMap<u64, Resident>>::new();
    let mut clock = 0_u64;

    let mut ordered = trace.to_vec();
    ordered.sort_by_key(|request| request.sequence);
    for request in ordered {
        metrics.requests = metrics.requests.saturating_add(1);
        clock = clock.saturating_add(1);
        let capacity = match policy {
            ResidencyPolicy::PerInstanceLru => capacity_per_instance,
            ResidencyPolicy::CoordinatedGlobal => {
                capacity_per_instance.saturating_mul(instance_count as usize)
            }
        };

        let cache = match policy {
            ResidencyPolicy::PerInstanceLru => local.entry(request.instance).or_default(),
            ResidencyPolicy::CoordinatedGlobal => &mut global,
        };
        let mut frontier = 0;
        for identity in &request.blocks {
            if let Some(resident) = cache.get_mut(identity) {
                resident.last_use = clock;
                frontier += 1;
            } else {
                break;
            }
        }
        metrics.prefix_hit_blocks = metrics.prefix_hit_blocks.saturating_add(frontier as u64);
        metrics.recomputed_blocks = metrics
            .recomputed_blocks
            .saturating_add(request.blocks.len().saturating_sub(frontier) as u64);
        if frontier == request.blocks.len() {
            metrics.full_prefix_hits = metrics.full_prefix_hits.saturating_add(1);
        }

        for identity in request.blocks.iter().skip(frontier) {
            if capacity == 0 {
                continue;
            }
            if !cache.contains_key(identity) && cache.len() >= capacity {
                if let Some(victim) = cache
                    .iter()
                    .min_by_key(|(key, value)| (value.last_use, **key))
                    .map(|(key, _)| *key)
                {
                    cache.remove(&victim);
                    metrics.evictions = metrics.evictions.saturating_add(1);
                }
            }
            cache.insert(*identity, Resident { last_use: clock });
        }
    }
    metrics
}

/// Computes a prefix-closed hit frontier from an arbitrary resident identity set.
#[must_use]
pub fn prefix_frontier(prompt: &[u64], resident: &BTreeSet<u64>) -> usize {
    prompt
        .iter()
        .take_while(|identity| resident.contains(identity))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(sequence: u64, instance: u32, session: u64, blocks: &[u64]) -> TraceRequest {
        TraceRequest {
            sequence,
            instance,
            session,
            blocks: blocks.to_vec(),
        }
    }

    #[test]
    fn coordinated_pool_avoids_cross_instance_duplicate_capacity() {
        let trace = [
            request(1, 0, 1, &[1, 2, 3]),
            request(2, 1, 2, &[1, 2, 3]),
            request(3, 1, 2, &[1, 2, 3]),
        ];
        let local = replay_trace(&trace, 3, 2, ResidencyPolicy::PerInstanceLru);
        let coordinated = replay_trace(&trace, 3, 2, ResidencyPolicy::CoordinatedGlobal);
        assert!(coordinated.prefix_hit_blocks >= local.prefix_hit_blocks);
        assert_eq!(coordinated.full_prefix_hits, 2);
    }

    #[test]
    fn missing_interior_block_closes_the_reusable_prefix() {
        let prompt = [1, 2, 3, 4];
        let resident = [1, 2, 4].into_iter().collect();
        assert_eq!(prefix_frontier(&prompt, &resident), 2);
    }

    #[test]
    fn zero_capacity_recomputes_every_block() {
        let trace = [request(1, 0, 1, &[4, 5])];
        let result = replay_trace(&trace, 0, 1, ResidencyPolicy::CoordinatedGlobal);
        assert_eq!(result.recomputed_blocks, 2);
        assert_eq!(result.prefix_hit_blocks, 0);
    }

    #[test]
    fn request_order_is_explicitly_sequence_sorted() {
        let trace = [request(2, 0, 1, &[1]), request(1, 0, 1, &[1])];
        let result = replay_trace(&trace, 1, 1, ResidencyPolicy::PerInstanceLru);
        assert_eq!(result.requests, 2);
        assert_eq!(result.prefix_hit_blocks, 1);
    }
}
