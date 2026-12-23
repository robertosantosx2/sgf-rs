//! Physical byte accounting for the simulator's RAM, VRAM, and storage tiers.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fmt;

/// A count of bytes used by a modeled resource.
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
#[must_use]
pub struct ResourceBytes(u64);

impl ResourceBytes {
    /// Creates a byte count from an unsigned number of bytes.
    pub const fn new(bytes: u64) -> Self {
        Self(bytes)
    }

    /// Returns the number of bytes.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }

    fn checked_add(self, other: Self) -> Option<Self> {
        self.0.checked_add(other.0).map(Self)
    }

    fn checked_sub(self, other: Self) -> Option<Self> {
        self.0.checked_sub(other.0).map(Self)
    }
}

impl fmt::Display for ResourceBytes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} bytes", self.0)
    }
}

/// A stable identity for one exact KV block in a replay.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
#[must_use]
pub struct BlockId(u64);

impl BlockId {
    /// Creates a block identity.
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Returns the underlying stable identity.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// A physical resource tier accounted for by the simulator.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
#[non_exhaustive]
pub enum ResourceTier {
    /// Host system memory.
    Ram,
    /// Device memory, including GPU VRAM.
    Vram,
    /// Host-backed persistent or spill storage.
    Storage,
}

/// Payload and explicit per-block overhead, all expressed in bytes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
#[must_use]
pub struct BlockFootprint {
    /// Exact KV payload bytes.
    pub payload: ResourceBytes,
    /// Directory, identity, and metadata bytes attributed to this block.
    pub metadata_overhead: ResourceBytes,
    /// Allocator or slab overhead attributed to this block.
    pub allocator_overhead: ResourceBytes,
}

impl BlockFootprint {
    /// Creates a footprint with explicit payload and overhead byte counts.
    pub const fn new(
        payload: ResourceBytes,
        metadata_overhead: ResourceBytes,
        allocator_overhead: ResourceBytes,
    ) -> Self {
        Self {
            payload,
            metadata_overhead,
            allocator_overhead,
        }
    }

    /// Returns payload plus modeled overhead, or no value on integer overflow.
    #[must_use]
    pub fn total_bytes(self) -> Option<ResourceBytes> {
        self.payload
            .checked_add(self.metadata_overhead)?
            .checked_add(self.allocator_overhead)
    }
}

/// Capacity limits for each independently accounted resource tier.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[must_use]
pub struct ResourceBudget {
    ram: ResourceBytes,
    vram: ResourceBytes,
    storage: ResourceBytes,
}

impl ResourceBudget {
    /// Creates a budget with explicit host RAM, VRAM, and storage capacities.
    pub const fn new(ram: ResourceBytes, vram: ResourceBytes, storage: ResourceBytes) -> Self {
        Self { ram, vram, storage }
    }

    /// Returns the capacity assigned to one resource tier.
    pub const fn capacity(self, tier: ResourceTier) -> ResourceBytes {
        match tier {
            ResourceTier::Ram => self.ram,
            ResourceTier::Vram => self.vram,
            ResourceTier::Storage => self.storage,
        }
    }
}

/// Current or peak occupancy for the three resource tiers.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[must_use]
pub struct ResourceUsage {
    ram: ResourceBytes,
    vram: ResourceBytes,
    storage: ResourceBytes,
}

impl ResourceUsage {
    /// Creates resource usage from explicit RAM, VRAM, and storage byte counts.
    pub(crate) const fn new(
        ram: ResourceBytes,
        vram: ResourceBytes,
        storage: ResourceBytes,
    ) -> Self {
        Self { ram, vram, storage }
    }

    /// Returns occupancy for one resource tier.
    pub const fn bytes(self, tier: ResourceTier) -> ResourceBytes {
        match tier {
            ResourceTier::Ram => self.ram,
            ResourceTier::Vram => self.vram,
            ResourceTier::Storage => self.storage,
        }
    }

    fn set(&mut self, tier: ResourceTier, value: ResourceBytes) {
        match tier {
            ResourceTier::Ram => self.ram = value,
            ResourceTier::Vram => self.vram = value,
            ResourceTier::Storage => self.storage = value,
        }
    }
}

/// A point-in-time occupancy report, including high-water marks.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
#[must_use]
pub struct ResourceSnapshot {
    /// Current occupancy, including all modeled overhead.
    pub current: ResourceUsage,
    /// Peak occupancy observed since the ledger was created.
    pub peak: ResourceUsage,
}

/// Failures returned by resource-ledger operations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ResourceLedgerError {
    /// The block identity is already allocated.
    DuplicateBlock(BlockId),
    /// The block identity is not currently allocated.
    UnknownBlock(BlockId),
    /// The requested footprint exceeds the remaining capacity of its tier.
    CapacityExceeded {
        /// Resource tier that could not satisfy the allocation.
        tier: ResourceTier,
        /// Total requested bytes, including overhead.
        requested: ResourceBytes,
        /// Remaining bytes available before the allocation.
        available: ResourceBytes,
    },
    /// A byte-count addition or subtraction overflowed an unsigned integer.
    ArithmeticOverflow,
}

impl fmt::Display for ResourceLedgerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateBlock(block) => {
                write!(formatter, "block {} is already allocated", block.get())
            }
            Self::UnknownBlock(block) => {
                write!(formatter, "block {} is not allocated", block.get())
            }
            Self::CapacityExceeded {
                tier,
                requested,
                available,
            } => {
                write!(
                    formatter,
                    "{tier:?} capacity exceeded: requested {requested}, available {available}"
                )
            }
            Self::ArithmeticOverflow => formatter.write_str("resource byte arithmetic overflow"),
        }
    }
}

impl std::error::Error for ResourceLedgerError {}

#[derive(Clone, Copy, Debug)]
struct Allocation {
    tier: ResourceTier,
    total: ResourceBytes,
}

/// Deterministic accounting of block allocations across physical resource tiers.
#[derive(Clone, Debug)]
#[must_use]
pub struct ResourceLedger {
    budget: ResourceBudget,
    current: ResourceUsage,
    peak: ResourceUsage,
    allocations: BTreeMap<BlockId, Allocation>,
}

impl ResourceLedger {
    /// Creates an empty ledger with fixed per-tier capacities.
    pub fn new(budget: ResourceBudget) -> Self {
        Self {
            budget,
            current: ResourceUsage::default(),
            peak: ResourceUsage::default(),
            allocations: BTreeMap::new(),
        }
    }

    /// Accounts one block allocation, including metadata and allocator overhead.
    ///
    /// # Errors
    ///
    /// Returns an error for duplicate identities, arithmetic overflow, or exhausted tier capacity.
    pub fn allocate(
        &mut self,
        block: BlockId,
        tier: ResourceTier,
        footprint: BlockFootprint,
    ) -> Result<(), ResourceLedgerError> {
        if self.allocations.contains_key(&block) {
            return Err(ResourceLedgerError::DuplicateBlock(block));
        }
        let total = footprint
            .total_bytes()
            .ok_or(ResourceLedgerError::ArithmeticOverflow)?;
        let used = self.current.bytes(tier);
        let available = self
            .budget
            .capacity(tier)
            .checked_sub(used)
            .ok_or(ResourceLedgerError::ArithmeticOverflow)?;
        if total > available {
            return Err(ResourceLedgerError::CapacityExceeded {
                tier,
                requested: total,
                available,
            });
        }
        let next = used
            .checked_add(total)
            .ok_or(ResourceLedgerError::ArithmeticOverflow)?;
        self.current.set(tier, next);
        self.peak.set(tier, self.peak.bytes(tier).max(next));
        self.allocations.insert(block, Allocation { tier, total });
        Ok(())
    }

    /// Releases one block and returns its original overhead-inclusive allocation size.
    ///
    /// # Errors
    ///
    /// Returns an error when the identity is not resident or accounting arithmetic fails.
    pub fn release(&mut self, block: BlockId) -> Result<ResourceBytes, ResourceLedgerError> {
        let allocation = *self
            .allocations
            .get(&block)
            .ok_or(ResourceLedgerError::UnknownBlock(block))?;
        let used = self.current.bytes(allocation.tier);
        let next = used
            .checked_sub(allocation.total)
            .ok_or(ResourceLedgerError::ArithmeticOverflow)?;
        self.allocations
            .remove(&block)
            .ok_or(ResourceLedgerError::UnknownBlock(block))?;
        self.current.set(allocation.tier, next);
        Ok(allocation.total)
    }

    /// Returns the fixed capacity limits.
    pub const fn budget(&self) -> ResourceBudget {
        self.budget
    }

    /// Returns current and peak occupancy.
    pub const fn snapshot(&self) -> ResourceSnapshot {
        ResourceSnapshot {
            current: self.current,
            peak: self.peak,
        }
    }

    /// Returns the number of blocks currently accounted for.
    #[must_use]
    pub fn len(&self) -> usize {
        self.allocations.len()
    }

    /// Returns whether no blocks are currently accounted for.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.allocations.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn footprint(payload: u64, metadata: u64, allocator: u64) -> BlockFootprint {
        BlockFootprint::new(
            ResourceBytes::new(payload),
            ResourceBytes::new(metadata),
            ResourceBytes::new(allocator),
        )
    }

    #[test]
    fn allocation_charges_payload_and_both_overhead_classes() {
        let budget = ResourceBudget::new(
            ResourceBytes::new(100),
            ResourceBytes::new(100),
            ResourceBytes::new(100),
        );
        let mut ledger = ResourceLedger::new(budget);
        ledger
            .allocate(BlockId::new(1), ResourceTier::Vram, footprint(60, 10, 5))
            .expect("allocation should fit");
        assert_eq!(
            ledger.snapshot().current.bytes(ResourceTier::Vram),
            ResourceBytes::new(75),
            "all explicit footprint components must be charged"
        );
    }

    #[test]
    fn allocation_cannot_exceed_tier_budget() {
        let budget = ResourceBudget::new(
            ResourceBytes::new(100),
            ResourceBytes::new(64),
            ResourceBytes::new(100),
        );
        let mut ledger = ResourceLedger::new(budget);
        let error = ledger
            .allocate(BlockId::new(7), ResourceTier::Vram, footprint(60, 4, 1))
            .expect_err("overhead-inclusive allocation must exceed VRAM capacity");
        assert_eq!(
            error,
            ResourceLedgerError::CapacityExceeded {
                tier: ResourceTier::Vram,
                requested: ResourceBytes::new(65),
                available: ResourceBytes::new(64),
            }
        );
        assert!(
            ledger.is_empty(),
            "failed allocation must not mutate ledger state"
        );
    }

    #[test]
    fn release_updates_current_usage_but_preserves_peak_usage() {
        let budget = ResourceBudget::new(
            ResourceBytes::new(100),
            ResourceBytes::new(100),
            ResourceBytes::new(100),
        );
        let mut ledger = ResourceLedger::new(budget);
        ledger
            .allocate(BlockId::new(3), ResourceTier::Ram, footprint(20, 2, 3))
            .expect("allocation should fit");
        assert_eq!(
            ledger
                .release(BlockId::new(3))
                .expect("block should be resident"),
            ResourceBytes::new(25)
        );
        let snapshot = ledger.snapshot();
        assert_eq!(
            snapshot.current.bytes(ResourceTier::Ram),
            ResourceBytes::new(0)
        );
        assert_eq!(
            snapshot.peak.bytes(ResourceTier::Ram),
            ResourceBytes::new(25)
        );
        assert!(ledger.is_empty());
    }

    #[test]
    fn duplicate_and_unknown_block_operations_are_rejected() {
        let budget = ResourceBudget::new(
            ResourceBytes::new(100),
            ResourceBytes::new(100),
            ResourceBytes::new(100),
        );
        let mut ledger = ResourceLedger::new(budget);
        ledger
            .allocate(BlockId::new(9), ResourceTier::Storage, footprint(1, 0, 0))
            .expect("initial allocation should fit");
        assert_eq!(
            ledger.allocate(BlockId::new(9), ResourceTier::Ram, footprint(1, 0, 0)),
            Err(ResourceLedgerError::DuplicateBlock(BlockId::new(9)))
        );
        assert_eq!(
            ledger.release(BlockId::new(10)),
            Err(ResourceLedgerError::UnknownBlock(BlockId::new(10)))
        );
    }
}
