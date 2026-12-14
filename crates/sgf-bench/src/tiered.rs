//! Multi-tier exact-prefix residency simulator with abstract transfer costs.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;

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

    /// Replays one request and returns its prefix-closed reachable frontier.
    pub fn access(&mut self, instance: u32, prompt: &[u64]) -> usize {
        self.metrics.requests = self.metrics.requests.saturating_add(1);
        let mut frontier = 0;
        for block in prompt {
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
                    }
                    self.metrics.peer_promotions = self.metrics.peer_promotions.saturating_add(1);
                    self.metrics.abstract_cost = self
                        .metrics
                        .abstract_cost
                        .saturating_add(self.config.peer_cost);
                    let _ = self.insert_local(instance, *block);
                }
                CacheTier::Host => {
                    self.metrics.host_hits = self.metrics.host_hits.saturating_add(1);
                    if let Some(resident) = self.host.get_mut(block) {
                        resident.last_use = self.clock;
                    }
                    self.metrics.host_promotions = self.metrics.host_promotions.saturating_add(1);
                    self.metrics.abstract_cost = self
                        .metrics
                        .abstract_cost
                        .saturating_add(self.config.host_cost);
                    if self.insert_local(instance, *block) {
                        self.host.remove(block);
                    }
                }
                CacheTier::Miss => break,
            }
            frontier += 1;
        }

        // Every block after the first hole must be recomputed, even if a later copy exists.
        let recomputed = prompt.len().saturating_sub(frontier) as u64;
        self.metrics.misses = self.metrics.misses.saturating_add(recomputed);
        self.metrics.abstract_cost = self
            .metrics
            .abstract_cost
            .saturating_add(self.config.recompute_cost.saturating_mul(recomputed));

        // Prefill creates the remaining suffix in the requesting instance.
        for block in prompt.iter().skip(frontier) {
            self.clock = self.clock.saturating_add(1);
            let _ = self.insert_local(instance, *block);
        }
        frontier
    }

    fn insert_local(&mut self, instance: u32, block: u64) -> bool {
        if self.config.local_capacity_blocks == 0 {
            return false;
        }
        let evicted = {
            let cache = self.local.entry(instance).or_default();
            if !cache.contains_key(&block) && cache.len() >= self.config.local_capacity_blocks {
                let victim = cache
                    .iter()
                    .min_by_key(|(identity, resident)| (resident.last_use, **identity))
                    .map(|(identity, _)| *identity);
                victim.and_then(|identity| {
                    cache.remove(&identity).map(|resident| (identity, resident))
                })
            } else {
                None
            }
        };
        if let Some((victim, resident)) = evicted {
            self.metrics.local_evictions = self.metrics.local_evictions.saturating_add(1);
            let peer_copy_remains = self
                .local
                .iter()
                .any(|(owner, cache)| *owner != instance && cache.contains_key(&victim));
            if peer_copy_remains {
                self.metrics.duplicate_hbm_reclaims =
                    self.metrics.duplicate_hbm_reclaims.saturating_add(1);
            } else {
                self.insert_host(victim, resident.last_use);
            }
        }
        self.local.entry(instance).or_default().insert(
            block,
            Resident {
                last_use: self.clock,
            },
        );
        true
    }

    fn insert_host(&mut self, block: u64, last_use: u64) {
        if self.config.host_capacity_blocks == 0 {
            return;
        }
        if !self.host.contains_key(&block)
            && self.host.len() >= self.config.host_capacity_blocks
            && let Some(victim) = self
                .host
                .iter()
                .min_by_key(|(identity, resident)| (resident.last_use, **identity))
                .map(|(identity, _)| *identity)
        {
            self.host.remove(&victim);
            self.metrics.host_evictions = self.metrics.host_evictions.saturating_add(1);
        }
        self.host.insert(block, Resident { last_use });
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
}
