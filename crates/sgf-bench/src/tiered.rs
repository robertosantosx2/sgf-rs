//! Multi-tier exact-prefix residency simulator with abstract transfer costs.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};

use sgf_recall::app::{AdaptivePrefixPortfolio, CachedBlock, EvictionCandidate};

/// Failure returned when a strict APP request is not monotonic within its session.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TieredAccessError {
    /// The observed request index is not greater than the previous accepted index.
    NonMonotonicRequest {
        /// Stable APP session identifier.
        session: u64,
        /// Most recently accepted request index.
        previous: u64,
        /// Rejected request index.
        observed: u64,
    },
}

impl std::fmt::Display for TieredAccessError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NonMonotonicRequest {
                session,
                previous,
                observed,
            } => write!(
                formatter,
                "APP request {observed} for session {session} is not after {previous}"
            ),
        }
    }
}

impl std::error::Error for TieredAccessError {}

/// Relative storage tier used by the abstract simulator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CacheTier {
    /// HBM owned by the requesting instance.
    LocalHbm,
    /// HBM owned by another instance.
    PeerHbm,
    /// Shared host memory.
    Host,
    /// No reusable copy; the suffix must be recomputed.
    Miss,
}

/// Abstract transfer-cost configuration.
///
/// Costs are caller-defined units, not measured microseconds or TTFT.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TieredConfig {
    /// Maximum resident blocks per instance.
    pub local_capacity_blocks: usize,
    /// Maximum shared host-resident blocks.
    pub host_capacity_blocks: usize,
    /// Relative cost of fetching one block from a peer.
    pub peer_cost: u64,
    /// Relative cost of fetching one block from host memory.
    pub host_cost: u64,
    /// Relative cost of recomputing one block.
    pub recompute_cost: u64,
}

/// Counters and abstract cost accumulated during tiered replay.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TieredMetrics {
    /// Number of requests.
    pub requests: u64,
    /// Prefix blocks served from requesting instance HBM.
    pub local_hits: u64,
    /// Prefix blocks fetched from another instance HBM.
    pub peer_hits: u64,
    /// Prefix blocks fetched from host memory.
    pub host_hits: u64,
    /// Prefix blocks that required recomputation.
    pub misses: u64,
    /// Physical local-HBM evictions.
    pub local_evictions: u64,
    /// Host-tier evictions.
    pub host_evictions: u64,
    /// HBM replicas reclaimed because another instance still held the logical block.
    pub duplicate_hbm_reclaims: u64,
    /// Blocks promoted from peer HBM to local HBM.
    pub peer_promotions: u64,
    /// Blocks promoted from host to local HBM.
    pub host_promotions: u64,
    /// Sum of configured abstract costs.
    pub abstract_cost: u64,
}

/// One deterministic resident block.
#[derive(Clone, Copy, Debug)]
struct Resident {
    last_use: u64,
    last_use_request: u64,
    session: u64,
    position: usize,
}

/// Multi-instance HBM plus one shared host tier.
///
/// The model is single-threaded and deterministic. It omits network topology, transfer
/// overlap, directory RPC, pinning, bytes-per-block, and actual tensor movement.
#[derive(Clone, Debug)]
pub struct TieredCache {
    config: TieredConfig,
    local: BTreeMap<u32, BTreeMap<u64, Resident>>,
    host: BTreeMap<u64, Resident>,
    clock: u64,
    metrics: TieredMetrics,
    app: AdaptivePrefixPortfolio,
    block_sessions: BTreeMap<u64, BTreeSet<u64>>,
    last_ordered_request: BTreeMap<u64, u64>,
}

impl TieredCache {
    /// Creates an empty tiered cache.
    #[must_use]
    pub fn new(config: TieredConfig) -> Self {
        Self {
            config,
            local: BTreeMap::new(),
            host: BTreeMap::new(),
            clock: 0,
            metrics: TieredMetrics::default(),
            app: AdaptivePrefixPortfolio::default(),
            block_sessions: BTreeMap::new(),
            last_ordered_request: BTreeMap::new(),
        }
    }

    /// Returns accumulated metrics.
    #[must_use]
    pub const fn metrics(&self) -> TieredMetrics {
        self.metrics
    }

    /// Returns current local and host occupancy.
    #[must_use]
    pub fn occupancy(&self) -> (usize, usize) {
        (
            self.local.values().map(BTreeMap::len).sum(),
            self.host.len(),
        )
    }

    /// Returns the first reachable tier for a block from one requesting instance.
    #[must_use]
    pub fn locate(&self, instance: u32, block: u64) -> CacheTier {
        if self
            .local
            .get(&instance)
            .is_some_and(|cache| cache.contains_key(&block))
        {
            return CacheTier::LocalHbm;
        }
        if self
            .local
            .iter()
            .any(|(owner, cache)| *owner != instance && cache.contains_key(&block))
        {
            return CacheTier::PeerHbm;
        }
        if self.host.contains_key(&block) {
            return CacheTier::Host;
        }
        CacheTier::Miss
    }

    /// Replays one request with the baseline local-LRU eviction policy.
    ///
    /// This compatibility entry point intentionally does not update APP session state.
    pub fn access(&mut self, instance: u32, prompt: &[u64]) -> usize {
        let request_index = self.metrics.requests.saturating_add(1);
        let monotonic_ms = self.clock;
        self.access_internal(instance, 0, request_index, monotonic_ms, prompt, false)
    }

    /// Replays one agentic request and uses APP to choose local and host eviction victims.
    ///
    /// Session and request identifiers must be stable within one replay. Prompt block IDs
    /// are synthetic exact-prefix identities for this simulator, not production digests.
    pub fn access_agentic(
        &mut self,
        instance: u32,
        session: u64,
        request_index: u64,
        monotonic_ms: u64,
        prompt: &[u64],
    ) -> usize {
        self.access_internal(instance, session, request_index, monotonic_ms, prompt, true)
    }

    /// Replays an APP request only when its per-session request index is strictly increasing.
    ///
    /// Validation occurs before policy, metrics, or residency state is mutated.
    ///
    /// # Errors
    ///
    /// Returns TieredAccessError::NonMonotonicRequest for a duplicate or older request.
    pub fn access_agentic_ordered(
        &mut self,
        instance: u32,
        session: u64,
        request_index: u64,
        monotonic_ms: u64,
        prompt: &[u64],
    ) -> Result<usize, TieredAccessError> {
        if let Some(previous) = self.last_ordered_request.get(&session).copied()
            && request_index <= previous
        {
            return Err(TieredAccessError::NonMonotonicRequest {
                session,
                previous,
                observed: request_index,
            });
        }
        let frontier =
            self.access_internal(instance, session, request_index, monotonic_ms, prompt, true);
        self.last_ordered_request.insert(session, request_index);
        Ok(frontier)
    }

    fn access_internal(
        &mut self,
        instance: u32,
        session: u64,
        request_index: u64,
        monotonic_ms: u64,
        prompt: &[u64],
        use_app: bool,
    ) -> usize {
        if use_app {
            self.app
                .observe_request(session, request_index, monotonic_ms, prompt);
            for block in prompt {
                let owners = self.block_sessions.entry(*block).or_default();
                owners.insert(session);
                if owners.len() > 1 {
                    self.app.mark_shared(*block);
                }
            }
        }

        self.metrics.requests = self.metrics.requests.saturating_add(1);
        let mut frontier = 0;
        for (position, block) in prompt.iter().enumerate() {
            self.clock = self.clock.saturating_add(1);
            let tier = self.locate(instance, *block);
            match tier {
                CacheTier::LocalHbm => {
                    self.metrics.local_hits = self.metrics.local_hits.saturating_add(1);
                    if let Some(resident) = self
                        .local
                        .get_mut(&instance)
                        .and_then(|cache| cache.get_mut(block))
                    {
                        resident.last_use = self.clock;
                        resident.last_use_request = request_index;
                    }
                }
                CacheTier::PeerHbm => {
                    self.metrics.peer_hits = self.metrics.peer_hits.saturating_add(1);
                    let peer_owner = self.local.iter().find_map(|(owner, cache)| {
                        (*owner != instance && cache.contains_key(block)).then_some(*owner)
                    });
                    if let Some(owner) = peer_owner
                        && let Some(resident) = self
                            .local
                            .get_mut(&owner)
                            .and_then(|cache| cache.get_mut(block))
                    {
                        resident.last_use = self.clock;
                        resident.last_use_request = request_index;
                    }
                    self.metrics.peer_promotions = self.metrics.peer_promotions.saturating_add(1);
                    self.metrics.abstract_cost = self
                        .metrics
                        .abstract_cost
                        .saturating_add(self.config.peer_cost);
                    let _ = self.insert_local(
                        instance,
                        *block,
                        session,
                        position,
                        request_index,
                        use_app,
                    );
                }
                CacheTier::Host => {
                    self.metrics.host_hits = self.metrics.host_hits.saturating_add(1);
                    if let Some(resident) = self.host.get_mut(block) {
                        resident.last_use = self.clock;
                        resident.last_use_request = request_index;
                    }
                    self.metrics.host_promotions = self.metrics.host_promotions.saturating_add(1);
                    self.metrics.abstract_cost = self
                        .metrics
                        .abstract_cost
                        .saturating_add(self.config.host_cost);
                    if self.insert_local(
                        instance,
                        *block,
                        session,
                        position,
                        request_index,
                        use_app,
                    ) {
                        self.host.remove(block);
                    }
                }
                CacheTier::Miss => break,
            }
            frontier += 1;
        }

        let recomputed = prompt.len().saturating_sub(frontier) as u64;
        self.metrics.misses = self.metrics.misses.saturating_add(recomputed);
        self.metrics.abstract_cost = self
            .metrics
            .abstract_cost
            .saturating_add(self.config.recompute_cost.saturating_mul(recomputed));

        for (position, block) in prompt.iter().enumerate().skip(frontier) {
            self.clock = self.clock.saturating_add(1);
            let _ = self.insert_local(instance, *block, session, position, request_index, use_app);
        }
        frontier
    }

    fn insert_local(
        &mut self,
        instance: u32,
        block: u64,
        session: u64,
        position: usize,
        request_index: u64,
        use_app: bool,
    ) -> bool {
        if self.config.local_capacity_blocks == 0 {
            return false;
        }
        let is_present = self
            .local
            .get(&instance)
            .is_some_and(|cache| cache.contains_key(&block));
        if !is_present
            && self
                .local
                .get(&instance)
                .is_some_and(|cache| cache.len() >= self.config.local_capacity_blocks)
        {
            let victim = self.select_local_victim(instance, use_app);
            if let Some(victim) = victim
                && let Some(resident) = self
                    .local
                    .get_mut(&instance)
                    .and_then(|cache| cache.remove(&victim))
            {
                self.metrics.local_evictions = self.metrics.local_evictions.saturating_add(1);
                let peer_copy_remains = self
                    .local
                    .iter()
                    .any(|(owner, cache)| *owner != instance && cache.contains_key(&victim));
                if peer_copy_remains {
                    self.metrics.duplicate_hbm_reclaims =
                        self.metrics.duplicate_hbm_reclaims.saturating_add(1);
                } else if !self.insert_host(
                    victim,
                    resident.last_use,
                    resident.session,
                    resident.position,
                    resident.last_use_request,
                    use_app,
                ) && use_app
                {
                    self.app.forget_unresident(victim);
                    self.block_sessions.remove(&victim);
                }
            } else {
                return false;
            }
        }
        self.local.entry(instance).or_default().insert(
            block,
            Resident {
                last_use: self.clock,
                last_use_request: request_index,
                session,
                position,
            },
        );
        true
    }

    fn select_local_victim(&self, instance: u32, use_app: bool) -> Option<u64> {
        let cache = self.local.get(&instance)?;
        if !use_app {
            return cache
                .iter()
                .min_by_key(|(identity, resident)| (resident.last_use, **identity))
                .map(|(identity, _)| *identity);
        }

        let mut private = Vec::new();
        let mut shared: Option<(u64, u64, u64)> = None;
        for (identity, resident) in cache {
            let block = CachedBlock {
                identity: *identity,
                position: resident.position,
            };
            let is_shared = self
                .block_sessions
                .get(identity)
                .is_some_and(|owners| owners.len() > 1);
            if is_shared {
                let candidate = (resident.last_use, *identity, resident.last_use_request);
                if shared.is_none_or(|current| (candidate.0, candidate.1) < (current.0, current.1))
                {
                    shared = Some(candidate);
                }
            } else {
                private.push(EvictionCandidate::Private {
                    session: resident.session,
                    block,
                });
            }
        }
        let shared_candidate =
            shared.map(
                |(_, identity, last_use_request)| EvictionCandidate::Shared {
                    block: CachedBlock {
                        identity,
                        position: cache.get(&identity).map_or(0, |resident| resident.position),
                    },
                    last_use_request,
                },
            );
        self.app
            .select_victim(
                &private,
                shared_candidate,
                self.metrics.requests,
                self.clock,
            )
            .map(|victim| victim.block.identity)
            .filter(|identity| cache.contains_key(identity))
            .or_else(|| {
                cache
                    .iter()
                    .min_by_key(|(identity, resident)| (resident.last_use, **identity))
                    .map(|(identity, _)| *identity)
            })
    }

    fn insert_host(
        &mut self,
        block: u64,
        last_use: u64,
        session: u64,
        position: usize,
        last_use_request: u64,
        use_app: bool,
    ) -> bool {
        if self.config.host_capacity_blocks == 0 {
            return false;
        }
        if let std::collections::btree_map::Entry::Occupied(mut entry) = self.host.entry(block) {
            entry.insert(Resident {
                last_use,
                last_use_request,
                session,
                position,
            });
            return true;
        }
        if self.host.len() >= self.config.host_capacity_blocks {
            let victim = self.select_host_victim(use_app);
            let Some(victim) = victim else {
                return false;
            };
            self.host.remove(&victim);
            self.metrics.host_evictions = self.metrics.host_evictions.saturating_add(1);
            let local_copy_remains = self.local.values().any(|cache| cache.contains_key(&victim));
            if use_app && !local_copy_remains {
                self.app.forget_unresident(victim);
                self.block_sessions.remove(&victim);
            }
        }
        self.host.insert(
            block,
            Resident {
                last_use,
                last_use_request,
                session,
                position,
            },
        );
        true
    }

    fn select_host_victim(&self, use_app: bool) -> Option<u64> {
        if self.host.is_empty() {
            return None;
        }
        if !use_app {
            return self
                .host
                .iter()
                .min_by_key(|(identity, resident)| (resident.last_use, **identity))
                .map(|(identity, _)| *identity);
        }
        let mut private = Vec::new();
        let mut shared: Option<(u64, u64, u64)> = None;
        for (identity, resident) in &self.host {
            let is_shared = self
                .block_sessions
                .get(identity)
                .is_some_and(|owners| owners.len() > 1);
            if is_shared {
                let candidate = (resident.last_use, *identity, resident.last_use_request);
                if shared.is_none_or(|current| (candidate.0, candidate.1) < (current.0, current.1))
                {
                    shared = Some(candidate);
                }
            } else {
                private.push(EvictionCandidate::Private {
                    session: resident.session,
                    block: CachedBlock {
                        identity: *identity,
                        position: resident.position,
                    },
                });
            }
        }
        let shared_candidate =
            shared.map(
                |(_, identity, last_use_request)| EvictionCandidate::Shared {
                    block: CachedBlock {
                        identity,
                        position: self
                            .host
                            .get(&identity)
                            .map_or(0, |resident| resident.position),
                    },
                    last_use_request,
                },
            );
        self.app
            .select_victim(
                &private,
                shared_candidate,
                self.metrics.requests,
                self.clock,
            )
            .map(|victim| victim.block.identity)
            .filter(|identity| self.host.contains_key(identity))
            .or_else(|| {
                self.host
                    .iter()
                    .min_by_key(|(identity, resident)| (resident.last_use, **identity))
                    .map(|(identity, _)| *identity)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> TieredConfig {
        TieredConfig {
            local_capacity_blocks: 4,
            host_capacity_blocks: 8,
            peer_cost: 3,
            host_cost: 8,
            recompute_cost: 20,
        }
    }

    #[test]
    fn peer_reuse_promotes_block_to_local_hbm() {
        let mut cache = TieredCache::new(config());
        assert_eq!(cache.access(0, &[1, 2, 3]), 0);
        assert_eq!(cache.locate(1, 1), CacheTier::PeerHbm);
        assert_eq!(cache.access(1, &[1, 2, 3]), 3);
        assert_eq!(cache.locate(1, 1), CacheTier::LocalHbm);
        assert_eq!(cache.metrics().peer_promotions, 3);
    }

    #[test]
    fn host_load_is_dropped_after_local_promotion() {
        let mut cache = TieredCache::new(config());
        cache.access(0, &[1, 2, 3, 4, 5]);
        assert_eq!(cache.locate(0, 1), CacheTier::Host);
        assert_eq!(cache.access(0, &[1]), 1);
        assert_eq!(cache.locate(0, 1), CacheTier::LocalHbm);
        assert_eq!(cache.locate(0, 1), CacheTier::LocalHbm);
        assert_eq!(cache.metrics().host_promotions, 1);
    }

    #[test]
    fn evicted_hbm_duplicate_is_reclaimed_before_host_demotion() {
        let mut cache = TieredCache::new(TieredConfig {
            local_capacity_blocks: 2,
            host_capacity_blocks: 8,
            peer_cost: 3,
            host_cost: 8,
            recompute_cost: 20,
        });
        cache.access(0, &[1, 2]);
        cache.access(1, &[1, 3]);
        cache.access(0, &[3, 4]);
        assert_eq!(cache.metrics().duplicate_hbm_reclaims, 1);
        assert_eq!(cache.locate(2, 1), CacheTier::PeerHbm);
    }

    #[test]
    fn app_evicts_obsolete_suffix_blocks_before_live_private_prefix() {
        let mut cache = TieredCache::new(TieredConfig {
            local_capacity_blocks: 3,
            host_capacity_blocks: 8,
            peer_cost: 3,
            host_cost: 8,
            recompute_cost: 20,
        });

        cache.access_agentic(0, 7, 1, 100, &[1, 2, 3]);
        cache.access_agentic(0, 7, 2, 200, &[1, 4, 5]);

        assert_eq!(cache.locate(0, 3), CacheTier::Host);
        assert_eq!(cache.locate(0, 2), CacheTier::Host);
        assert_eq!(cache.locate(0, 1), CacheTier::LocalHbm);
        assert_eq!(cache.locate(0, 4), CacheTier::LocalHbm);
        assert_eq!(cache.locate(0, 5), CacheTier::LocalHbm);
    }

    #[test]
    fn app_marks_cross_session_prefixes_shared_and_preserves_them() {
        let mut cache = TieredCache::new(TieredConfig {
            local_capacity_blocks: 2,
            host_capacity_blocks: 8,
            peer_cost: 3,
            host_cost: 8,
            recompute_cost: 20,
        });

        cache.access_agentic(0, 1, 1, 100, &[10, 11]);
        cache.access_agentic(0, 2, 2, 200, &[10, 12]);

        assert_eq!(cache.locate(0, 10), CacheTier::LocalHbm);
        assert_eq!(cache.locate(0, 11), CacheTier::Host);
        assert_eq!(cache.locate(0, 12), CacheTier::LocalHbm);
    }

    #[test]
    fn first_missing_block_closes_prefix_even_if_later_block_is_cached() {
        let mut cache = TieredCache::new(config());
        cache.access(0, &[1, 2, 3]);
        assert_eq!(cache.access(0, &[1, 99, 3]), 1);
    }

    #[test]
    fn zero_local_capacity_preserves_host_copy_after_promotion_attempt() {
        let mut cfg = config();
        cfg.local_capacity_blocks = 0;
        let mut cache = TieredCache::new(cfg);
        assert_eq!(cache.access(0, &[1, 2]), 0);
        assert_eq!(cache.occupancy(), (0, 0));
        let mut host_cache = TieredCache::new(config());
        host_cache.access(0, &[1, 2, 3, 4, 5]);
        assert_eq!(host_cache.locate(0, 1), CacheTier::Host);
        host_cache.config.local_capacity_blocks = 0;
        assert_eq!(host_cache.access(0, &[1]), 1);
        assert_eq!(host_cache.locate(0, 1), CacheTier::Host);
    }

    #[test]
    fn shared_prefix_remains_reachable_from_peer_after_cross_session_pressure() {
        let mut cache = TieredCache::new(TieredConfig {
            local_capacity_blocks: 2,
            host_capacity_blocks: 4,
            peer_cost: 3,
            host_cost: 8,
            recompute_cost: 20,
        });

        cache.access_agentic(0, 10, 1, 100, &[70, 71]);
        cache.access_agentic(0, 20, 1, 200, &[70, 72]);

        assert_ne!(cache.locate(0, 70), CacheTier::Miss);
        assert_eq!(cache.access_agentic(1, 30, 1, 300, &[70, 73]), 1);
        assert_eq!(cache.locate(1, 70), CacheTier::LocalHbm);
        assert_ne!(cache.locate(0, 70), CacheTier::Miss);
        assert!(cache.metrics().peer_hits + cache.metrics().host_hits >= 1);
    }
    #[test]
    fn ordered_agentic_access_rejects_duplicate_and_stale_requests_without_mutation() {
        let mut cache = TieredCache::new(config());
        assert_eq!(cache.access_agentic_ordered(0, 77, 4, 100, &[1, 2]), Ok(0));
        let metrics = cache.metrics();
        let occupancy = cache.occupancy();

        assert_eq!(
            cache.access_agentic_ordered(0, 77, 4, 200, &[9]),
            Err(TieredAccessError::NonMonotonicRequest {
                session: 77,
                previous: 4,
                observed: 4,
            })
        );
        assert_eq!(
            cache.access_agentic_ordered(0, 77, 3, 300, &[8]),
            Err(TieredAccessError::NonMonotonicRequest {
                session: 77,
                previous: 4,
                observed: 3,
            })
        );
        assert_eq!(cache.metrics(), metrics);
        assert_eq!(cache.occupancy(), occupancy);
        assert_eq!(cache.locate(0, 1), CacheTier::LocalHbm);
        assert_eq!(cache.locate(0, 9), CacheTier::Miss);
        assert_eq!(cache.access_agentic_ordered(0, 77, 5, 400, &[1, 3]), Ok(1));
    }
}
