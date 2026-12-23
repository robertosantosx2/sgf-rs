//! Time-weighted occupancy accounting for modeled physical resource tiers.
#![forbid(unsafe_code)]

use crate::resource_model::{ResourceBytes, ResourceSnapshot, ResourceTier, ResourceUsage};

/// Errors returned when recording resource occupancy over time.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ResourceTimelineError {
    /// A sample timestamp is not strictly greater than the previous timestamp.
    NonMonotonicTick {
        /// Previous accepted timestamp.
        previous: u64,
        /// Rejected timestamp.
        observed: u64,
    },
}

impl std::fmt::Display for ResourceTimelineError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NonMonotonicTick { previous, observed } => write!(
                formatter,
                "resource timeline tick {observed} is not after previous tick {previous}"
            ),
        }
    }
}

impl std::error::Error for ResourceTimelineError {}

/// Time-integrated occupancy and peak usage through the latest sample.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub struct ResourceTimelineSnapshot {
    /// Elapsed logical ticks between the first and latest samples.
    pub elapsed_ticks: u64,
    /// RAM byte-ticks accumulated between samples.
    pub ram_byte_ticks: u128,
    /// VRAM byte-ticks accumulated between samples.
    pub vram_byte_ticks: u128,
    /// Storage byte-ticks accumulated between samples.
    pub storage_byte_ticks: u128,
    /// Maximum upstream ledger high-water mark seen in recorded samples.
    ///
    /// This may include occupancy from before the timeline's first sample when
    /// the source ledger was already active.
    pub peak: ResourceUsage,
}

impl ResourceTimelineSnapshot {
    /// Returns accumulated byte-ticks for one resource tier.
    #[must_use]
    pub const fn byte_ticks(self, tier: ResourceTier) -> u128 {
        match tier {
            ResourceTier::Ram => self.ram_byte_ticks,
            ResourceTier::Vram => self.vram_byte_ticks,
            ResourceTier::Storage => self.storage_byte_ticks,
        }
    }
}

/// Integrates sampled occupancy using a piecewise-constant, right-continuous model.
///
/// A sample at tick T describes occupancy from T until the next sample. The first
/// sample establishes the initial state and contributes no duration by itself.
/// The reported peak is the maximum upstream ledger high-water mark in the samples;
/// it can therefore include occupancy from before the first timeline tick.
#[derive(Clone, Copy, Debug, Default)]
#[must_use]
pub struct ResourceTimeline {
    first_tick: Option<u64>,
    last_tick: Option<u64>,
    current: ResourceUsage,
    peak: ResourceUsage,
    ram_byte_ticks: u128,
    vram_byte_ticks: u128,
    storage_byte_ticks: u128,
}

impl ResourceTimeline {
    /// Creates an empty resource timeline.
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a ledger snapshot at a strictly increasing logical tick.
    ///
    /// The occupancy from the previous sample is integrated up to this tick.
    ///
    /// # Errors
    ///
    /// Returns an error when the supplied timestamp is not strictly increasing.
    pub fn record(
        &mut self,
        tick: u64,
        snapshot: ResourceSnapshot,
    ) -> Result<(), ResourceTimelineError> {
        let mut next = *self;
        if let Some(previous) = self.last_tick {
            if tick <= previous {
                return Err(ResourceTimelineError::NonMonotonicTick {
                    previous,
                    observed: tick,
                });
            }
            let duration = u128::from(tick - previous);
            next.ram_byte_ticks = integrate(
                next.ram_byte_ticks,
                self.current.bytes(ResourceTier::Ram),
                duration,
            );
            next.vram_byte_ticks = integrate(
                next.vram_byte_ticks,
                self.current.bytes(ResourceTier::Vram),
                duration,
            );
            next.storage_byte_ticks = integrate(
                next.storage_byte_ticks,
                self.current.bytes(ResourceTier::Storage),
                duration,
            );
        } else {
            next.first_tick = Some(tick);
        }
        next.last_tick = Some(tick);
        next.current = snapshot.current;
        next.peak = max_usage(self.peak, snapshot.peak);
        *self = next;
        Ok(())
    }

    /// Returns the integrated metrics through the latest recorded tick.
    #[must_use]
    pub const fn snapshot(&self) -> ResourceTimelineSnapshot {
        ResourceTimelineSnapshot {
            elapsed_ticks: match (self.first_tick, self.last_tick) {
                (Some(first), Some(last)) => last - first,
                _ => 0,
            },
            ram_byte_ticks: self.ram_byte_ticks,
            vram_byte_ticks: self.vram_byte_ticks,
            storage_byte_ticks: self.storage_byte_ticks,
            peak: self.peak,
        }
    }
}

fn integrate(accumulated: u128, occupancy: ResourceBytes, duration: u128) -> u128 {
    // Every occupancy and the total elapsed duration are bounded by u64::MAX.
    // Therefore the complete per-tier integral is at most u64::MAX squared,
    // which is strictly smaller than u128::MAX.
    accumulated + u128::from(occupancy.get()) * duration
}

fn max_usage(left: ResourceUsage, right: ResourceUsage) -> ResourceUsage {
    ResourceUsage::new(
        ResourceBytes::new(
            left.bytes(ResourceTier::Ram)
                .get()
                .max(right.bytes(ResourceTier::Ram).get()),
        ),
        ResourceBytes::new(
            left.bytes(ResourceTier::Vram)
                .get()
                .max(right.bytes(ResourceTier::Vram).get()),
        ),
        ResourceBytes::new(
            left.bytes(ResourceTier::Storage)
                .get()
                .max(right.bytes(ResourceTier::Storage).get()),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_model::{ResourceBudget, ResourceLedger};

    fn sample(ram: u64, vram: u64, storage: u64) -> ResourceSnapshot {
        let budget = ResourceBudget::new(
            ResourceBytes::new(1_000),
            ResourceBytes::new(1_000),
            ResourceBytes::new(1_000),
        );
        let mut ledger = ResourceLedger::new(budget);
        for (index, (tier, bytes)) in [
            (ResourceTier::Ram, ram),
            (ResourceTier::Vram, vram),
            (ResourceTier::Storage, storage),
        ]
        .into_iter()
        .enumerate()
        {
            if bytes > 0 {
                ledger
                    .allocate(
                        crate::resource_model::BlockId::new(index as u64 + 1),
                        tier,
                        crate::resource_model::BlockFootprint::new(
                            ResourceBytes::new(bytes),
                            ResourceBytes::new(0),
                            ResourceBytes::new(0),
                        ),
                    )
                    .expect("sample allocation should fit");
            }
        }
        ledger.snapshot()
    }

    #[test]
    fn integrates_piecewise_constant_occupancy_and_tracks_peaks() {
        let mut timeline = ResourceTimeline::new();
        timeline
            .record(10, sample(100, 50, 0))
            .expect("first sample");
        timeline
            .record(15, sample(40, 20, 10))
            .expect("second sample");
        timeline.record(20, sample(0, 0, 0)).expect("third sample");

        let result = timeline.snapshot();
        assert_eq!(result.elapsed_ticks, 10);
        assert_eq!(result.byte_ticks(ResourceTier::Ram), 700);
        assert_eq!(result.byte_ticks(ResourceTier::Vram), 350);
        assert_eq!(result.byte_ticks(ResourceTier::Storage), 50);
        assert_eq!(result.peak.bytes(ResourceTier::Ram).get(), 100);
        assert_eq!(result.peak.bytes(ResourceTier::Vram).get(), 50);
    }

    #[test]
    fn integrates_maximum_u64_occupancy_over_maximum_elapsed_ticks() {
        let maximum = ResourceBytes::new(u64::MAX);
        let full = ResourceUsage::new(maximum, maximum, maximum);
        let mut timeline = ResourceTimeline::new();
        timeline
            .record(
                0,
                ResourceSnapshot {
                    current: full,
                    peak: full,
                },
            )
            .expect("initial sample should be accepted");
        timeline
            .record(u64::MAX, ResourceSnapshot::default())
            .expect("maximum elapsed duration should be accepted");

        let expected = u128::from(u64::MAX) * u128::from(u64::MAX);
        let result = timeline.snapshot();
        assert_eq!(result.elapsed_ticks, u64::MAX);
        assert_eq!(result.ram_byte_ticks, expected);
        assert_eq!(result.vram_byte_ticks, expected);
        assert_eq!(result.storage_byte_ticks, expected);
    }

    #[test]
    fn preserves_source_ledger_high_water_mark_when_sampling_begins_mid_run() {
        let budget = ResourceBudget::new(
            ResourceBytes::new(1_000),
            ResourceBytes::new(1_000),
            ResourceBytes::new(1_000),
        );
        let mut ledger = ResourceLedger::new(budget);
        ledger
            .allocate(
                crate::resource_model::BlockId::new(1),
                ResourceTier::Ram,
                crate::resource_model::BlockFootprint::new(
                    ResourceBytes::new(80),
                    ResourceBytes::new(0),
                    ResourceBytes::new(0),
                ),
            )
            .expect("initial allocation should fit");
        assert_eq!(
            ledger
                .release(crate::resource_model::BlockId::new(1))
                .expect("allocation should be released"),
            ResourceBytes::new(80),
        );

        let mut timeline = ResourceTimeline::new();
        timeline
            .record(10, ledger.snapshot())
            .expect("first timeline sample");
        timeline
            .record(20, ledger.snapshot())
            .expect("second timeline sample");

        let result = timeline.snapshot();
        assert_eq!(result.ram_byte_ticks, 0);
        assert_eq!(result.peak.bytes(ResourceTier::Ram).get(), 80);
    }

    #[test]
    fn rejects_non_monotonic_samples_without_mutating_the_timeline() {
        let mut timeline = ResourceTimeline::new();
        timeline.record(8, sample(12, 0, 0)).expect("first sample");
        let before = timeline.snapshot();
        assert_eq!(
            timeline.record(8, sample(0, 0, 0)),
            Err(ResourceTimelineError::NonMonotonicTick {
                previous: 8,
                observed: 8,
            })
        );
        assert_eq!(timeline.snapshot(), before);
    }

    #[test]
    fn first_sample_establishes_a_baseline_without_inventing_elapsed_time() {
        let mut timeline = ResourceTimeline::new();
        timeline
            .record(500, sample(64, 0, 0))
            .expect("first sample");
        let result = timeline.snapshot();
        assert_eq!(result.elapsed_ticks, 0);
        assert_eq!(result.byte_ticks(ResourceTier::Ram), 0);
        assert_eq!(result.peak.bytes(ResourceTier::Ram).get(), 64);
    }
}
