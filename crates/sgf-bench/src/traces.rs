//! Deterministic synthetic traces for interleaved agentic coding workloads.
#![forbid(unsafe_code)]

use crate::simulator::{ReplayMetrics, ResidencyPolicy, TraceRequest, replay_trace};

/// Configuration for a deterministic multi-session coding-agent trace.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SyntheticTraceConfig {
    /// Number of independently interleaved sessions.
    pub sessions: u32,
    /// Number of requests emitted per session.
    pub requests_per_session: u32,
    /// Shared leading prefix length across sessions.
    pub shared_prefix_blocks: u32,
    /// Maximum session-private suffix length.
    pub max_private_suffix_blocks: u32,
    /// Number of serving instances.
    pub instances: u32,
    /// Rewrite interval; zero disables explicit suffix rewrites.
    pub rewrite_every: u32,
}

/// One generated request plus short-response and think-time metadata.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SyntheticAgenticRequest {
    /// Prefix-cache request replayed by the simulator.
    pub request: TraceRequest,
    /// Synthetic short completion length, in tokens.
    pub output_tokens: u16,
    /// Inter-request tool/agent think time, in milliseconds.
    pub think_time_ms: u32,
    /// True when this request intentionally rewrites a previous suffix.
    pub rewrote_context: bool,
}

/// Reproducible trace and its seed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SyntheticAgenticTrace {
    /// Seed used by the deterministic generator.
    pub seed: u64,
    /// Requests in global arrival order.
    pub requests: Vec<SyntheticAgenticRequest>,
}

/// Paired policy replay results for one identical trace and capacity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PairedReplay {
    /// Independent per-instance LRU result.
    pub per_instance_lru: ReplayMetrics,
    /// Coordinated global logical-residency result.
    pub coordinated: ReplayMetrics,
    /// Additional prefix-hit blocks under coordinated residency.
    pub prefix_hit_block_delta: i64,
    /// Difference in evictions (coordinated minus LRU).
    pub eviction_delta: i64,
}

#[derive(Clone, Copy, Debug)]
struct Generator(u64);

impl Generator {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn range(&mut self, upper: u64) -> u64 {
        if upper == 0 { 0 } else { self.next() % upper }
    }
}

/// Generates interleaved sessions sharing leading prefixes and occasionally rewriting tails.
///
/// The generator uses only a local seeded PRNG and stable integer block identities. These
/// identities are synthetic fixtures, not cryptographic cache keys or production trace data.
#[must_use]
pub fn generate_agentic_trace(seed: u64, config: SyntheticTraceConfig) -> SyntheticAgenticTrace {
    let mut rng = Generator(seed.max(1));
    let mut prompts = vec![Vec::<u64>::new(); config.sessions as usize];
    let mut requests = Vec::new();
    let mut sequence = 0_u64;
    let shared = (1..=config.shared_prefix_blocks as u64).collect::<Vec<_>>();

    for turn in 0..config.requests_per_session {
        for session in 0..config.sessions {
            let index = session as usize;
            let rewrote = config.rewrite_every > 0 && turn > 0 && turn % config.rewrite_every == 0;
            let mut prompt = if prompts[index].is_empty() {
                shared.clone()
            } else {
                prompts[index].clone()
            };
            if rewrote && prompt.len() > config.shared_prefix_blocks as usize {
                let retained = config.shared_prefix_blocks as usize
                    + rng.range((prompt.len() - config.shared_prefix_blocks as usize) as u64)
                        as usize;
                prompt.truncate(retained);
            }
            let suffix_limit = config.max_private_suffix_blocks as usize;
            let current_suffix = prompt
                .len()
                .saturating_sub(config.shared_prefix_blocks as usize);
            let target_suffix = if suffix_limit == 0 {
                0
            } else if rewrote {
                rng.range(suffix_limit as u64) as usize
            } else {
                current_suffix.saturating_add(1).min(suffix_limit)
            };
            while prompt.len() > config.shared_prefix_blocks as usize + target_suffix {
                prompt.pop();
            }
            while prompt.len() < config.shared_prefix_blocks as usize + target_suffix {
                let identity = (u64::from(session) + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                    ^ (u64::from(turn) + 1).rotate_left(17)
                    ^ (prompt.len() as u64).rotate_left(31)
                    ^ rng.next();
                prompt.push(identity.max(config.shared_prefix_blocks as u64 + 1));
            }
            prompts[index] = prompt.clone();
            sequence = sequence.saturating_add(1);
            requests.push(SyntheticAgenticRequest {
                request: TraceRequest {
                    sequence,
                    instance: if config.instances == 0 {
                        0
                    } else {
                        session % config.instances
                    },
                    session: u64::from(session),
                    blocks: prompt,
                },
                output_tokens: (8 + rng.range(57)) as u16,
                think_time_ms: (100 + rng.range(4_900)) as u32,
                rewrote_context: rewrote,
            });
        }
    }

    SyntheticAgenticTrace { seed, requests }
}

/// Replays the same generated request sequence under both baseline residency policies.
#[must_use]
pub fn compare_lru_and_coordinated(
    trace: &SyntheticAgenticTrace,
    capacity_per_instance: usize,
    instance_count: u32,
) -> PairedReplay {
    let requests = trace.iter_requests();
    let per_instance_lru = replay_trace(
        &requests,
        capacity_per_instance,
        instance_count,
        ResidencyPolicy::PerInstanceLru,
    );
    let coordinated = replay_trace(
        &requests,
        capacity_per_instance,
        instance_count,
        ResidencyPolicy::CoordinatedGlobal,
    );
    PairedReplay {
        per_instance_lru,
        coordinated,
        prefix_hit_block_delta: coordinated.prefix_hit_blocks as i64
            - per_instance_lru.prefix_hit_blocks as i64,
        eviction_delta: coordinated.evictions as i64 - per_instance_lru.evictions as i64,
    }
}

impl SyntheticAgenticTrace {
    /// Projects generated events into the simulator's request-only schema.
    #[must_use]
    pub fn iter_requests(&self) -> Vec<TraceRequest> {
        self.requests
            .iter()
            .map(|event| event.request.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> SyntheticTraceConfig {
        SyntheticTraceConfig {
            sessions: 4,
            requests_per_session: 12,
            shared_prefix_blocks: 3,
            max_private_suffix_blocks: 8,
            instances: 2,
            rewrite_every: 3,
        }
    }

    #[test]
    fn generator_is_reproducible_for_same_seed() {
        assert_eq!(
            generate_agentic_trace(42, config()),
            generate_agentic_trace(42, config())
        );
    }

    #[test]
    fn trace_interleaves_sessions_and_contains_short_outputs() {
        let trace = generate_agentic_trace(9, config());
        assert_eq!(trace.requests.len(), 48);
        assert!(trace.requests.iter().all(|event| event.output_tokens < 65));
        assert!(trace.requests.iter().any(|event| event.rewrote_context));
        assert_eq!(trace.requests[0].request.session, 0);
        assert_eq!(trace.requests[1].request.session, 1);
    }

    #[test]
    fn paired_replay_uses_identical_request_count() {
        let trace = generate_agentic_trace(123, config());
        let result = compare_lru_and_coordinated(&trace, 32, 2);
        assert_eq!(result.per_instance_lru.requests, 48);
        assert_eq!(result.coordinated.requests, 48);
        assert_eq!(
            result.prefix_hit_block_delta,
            result.coordinated.prefix_hit_blocks as i64
                - result.per_instance_lru.prefix_hit_blocks as i64
        );
    }
}
