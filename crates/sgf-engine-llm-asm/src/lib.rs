//! Safe, source-verified mapping between the llm.asm scheduler work-row ABI
//! and SGF-RS observer events.
//!
//! This crate deliberately does not link to the NASM scheduler or declare
//! foreign functions. It validates and translates copied work metadata only;
//! a native executor bridge remains a separate integration step.

use sgf_engine_observer::{EventKind, EventRecord, NO_SLOT, WorkKind};

/// llm.asm scheduler revision whose public work-row layout is mirrored here.
///
/// The revision is the squash merge commit for llm.asm PR #14.
pub const SCHEDULER_REVISION: &str = "3522596a2c73af16fede0ddc2e085dd97a8d3b07";

/// Size in bytes of the NASM `struc work` record on Linux x86-64 System V.
pub const SCHEDULER_WORK_SIZE: usize = 24;

/// A copied scheduler work row, matching the NASM `struc work` layout.
///
/// Field offsets are: slot 0, kind 4, position 8, count 12, version 16.
/// The row contains no pointers and owns no scheduler memory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(C)]
pub struct SchedulerWork {
    /// Scheduler slot index.
    pub slot: u32,
    /// Scheduler work kind: 1 = prefill, 2 = decode.
    pub kind: u32,
    /// Absolute token position.
    pub position: u32,
    /// Number of tokens in this work row.
    pub token_count: u32,
    /// Slot version used to fence stale work.
    pub slot_version: u64,
}

/// Failure to validate a scheduler row or observer event.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdapterError {
    /// The scheduler uses the reserved no-slot sentinel.
    MissingSlot,
    /// The scheduler work kind is not prefill (1) or decode (2).
    UnknownWorkKind(u32),
    /// A work row cannot contain zero tokens.
    EmptyWork,
    /// A zero slot version cannot fence stale work.
    ZeroSlotVersion,
    /// The event kind is not a work-planned or work-completed event.
    NotWorkEvent,
    /// The observer event does not describe a valid scheduler work row.
    InvalidObserverWork,
}

impl SchedulerWork {
    /// Validates invariants shared by planned and completed scheduler rows.
    pub fn validate(self) -> Result<(), AdapterError> {
        if self.slot == NO_SLOT {
            return Err(AdapterError::MissingSlot);
        }
        match self.kind {
            1 | 2 => {}
            other => return Err(AdapterError::UnknownWorkKind(other)),
        }
        if self.token_count == 0 {
            return Err(AdapterError::EmptyWork);
        }
        if self.slot_version == 0 {
            return Err(AdapterError::ZeroSlotVersion);
        }
        Ok(())
    }

    /// Converts this row into a copied SGF observer event.
    ///
    /// The caller supplies generation, sequence and request identity from the
    /// owning runtime. `result` and `free_pages` are observational metadata;
    /// neither value affects scheduler state.
    pub fn to_event_record(
        self,
        event_kind: EventKind,
        arena_generation: u64,
        event_sequence: u64,
        request_key: u64,
        result: i64,
        free_pages: u32,
    ) -> Result<EventRecord, AdapterError> {
        self.validate()?;
        let work_kind = match self.kind {
            1 => WorkKind::Prefill,
            2 => WorkKind::Decode,
            other => return Err(AdapterError::UnknownWorkKind(other)),
        };
        if !matches!(
            event_kind,
            EventKind::WorkPlanned | EventKind::WorkCompleted
        ) {
            return Err(AdapterError::NotWorkEvent);
        }
        Ok(EventRecord {
            event_kind,
            work_kind,
            arena_generation,
            event_sequence,
            request_key,
            slot: self.slot,
            slot_version: self.slot_version,
            position: self.position,
            token_count: self.token_count,
            result,
            free_pages,
        })
    }

    /// Reconstructs a validated scheduler row from a planned/completed event.
    pub fn from_event_record(record: EventRecord) -> Result<Self, AdapterError> {
        if !matches!(
            record.event_kind,
            EventKind::WorkPlanned | EventKind::WorkCompleted
        ) {
            return Err(AdapterError::NotWorkEvent);
        }
        let kind = match record.work_kind {
            WorkKind::Prefill => 1,
            WorkKind::Decode => 2,
            WorkKind::None => return Err(AdapterError::InvalidObserverWork),
        };
        let row = Self {
            slot: record.slot,
            kind,
            position: record.position,
            token_count: record.token_count,
            slot_version: record.slot_version,
        };
        row.validate()
            .map_err(|_| AdapterError::InvalidObserverWork)?;
        Ok(row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sgf_engine_observer::ReplayState;
    use std::mem::{align_of, offset_of, size_of};

    fn row() -> SchedulerWork {
        SchedulerWork {
            slot: 7,
            kind: 2,
            position: 128,
            token_count: 1,
            slot_version: 19,
        }
    }

    #[test]
    fn work_layout_matches_nasm_scheduler_abi() {
        assert_eq!(size_of::<SchedulerWork>(), SCHEDULER_WORK_SIZE);
        assert_eq!(align_of::<SchedulerWork>(), 8);
        assert_eq!(offset_of!(SchedulerWork, slot), 0);
        assert_eq!(offset_of!(SchedulerWork, kind), 4);
        assert_eq!(offset_of!(SchedulerWork, position), 8);
        assert_eq!(offset_of!(SchedulerWork, token_count), 12);
        assert_eq!(offset_of!(SchedulerWork, slot_version), 16);
    }

    #[test]
    fn scheduler_row_round_trips_through_observer_codec() {
        let planned = row()
            .to_event_record(EventKind::WorkPlanned, 3, 41, 99, 0, 12)
            .expect("valid planned row");
        let decoded = EventRecord::decode(&planned.encode()).expect("valid codec record");
        assert_eq!(SchedulerWork::from_event_record(decoded), Ok(row()));
    }

    #[test]
    fn prefill_and_decode_map_to_the_published_work_kind_values() {
        for (kind, expected) in [(1, WorkKind::Prefill), (2, WorkKind::Decode)] {
            let event = SchedulerWork { kind, ..row() }
                .to_event_record(EventKind::WorkPlanned, 1, 1, 1, 0, 0)
                .expect("known scheduler kind");
            assert_eq!(event.work_kind, expected);
        }
    }

    #[test]
    fn rejects_invalid_rows_and_non_work_events() {
        assert_eq!(
            SchedulerWork {
                slot: NO_SLOT,
                ..row()
            }
            .validate(),
            Err(AdapterError::MissingSlot)
        );
        assert_eq!(
            SchedulerWork { kind: 3, ..row() }.validate(),
            Err(AdapterError::UnknownWorkKind(3))
        );
        assert_eq!(
            SchedulerWork {
                token_count: 0,
                ..row()
            }
            .validate(),
            Err(AdapterError::EmptyWork)
        );
        assert_eq!(
            SchedulerWork {
                slot_version: 0,
                ..row()
            }
            .validate(),
            Err(AdapterError::ZeroSlotVersion)
        );
        assert_eq!(
            row().to_event_record(EventKind::SlotReleased, 1, 1, 1, 0, 0),
            Err(AdapterError::NotWorkEvent)
        );
    }

    #[test]
    fn planned_and_completed_events_replay_as_one_work_item() {
        let mut replay = ReplayState::default();
        let created = EventRecord {
            event_kind: EventKind::ArenaCreated,
            work_kind: WorkKind::None,
            arena_generation: 5,
            event_sequence: 1,
            request_key: 0,
            slot: NO_SLOT,
            slot_version: 0,
            position: 0,
            token_count: 0,
            result: 0,
            free_pages: 32,
        };
        replay.apply(created).expect("arena created");
        let planned = row()
            .to_event_record(EventKind::WorkPlanned, 5, 2, 77, 0, 31)
            .expect("planned event");
        replay.apply(planned).expect("work planned");
        assert_eq!(replay.pending_work(), 1);
        let completed = row()
            .to_event_record(EventKind::WorkCompleted, 5, 3, 77, 0, 30)
            .expect("completed event");
        replay.apply(completed).expect("work completed");
        assert_eq!(replay.pending_work(), 0);
        assert_eq!(replay.work_planned, 1);
        assert_eq!(replay.work_completed, 1);
    }
}

/// Token positions per physical page in the imported llm.asm scheduler ABI.
pub const SCHEDULER_PAGE_TOKENS: u32 = 16;

/// Checked geometry for the page-major Qwen3 K/V plane proposal from llm.asm PR #16.
///
/// K and V are separate planes. Each plane is laid out as
/// `[physical_page][layer][kv_head][token_in_page][head_dim]`.
/// The physical page index must come from the scheduler owner; this crate does
/// not infer it from a logical slot or token position.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PagedKvLayout {
    pub physical_pages: u32,
    pub layers: u32,
    pub kv_heads: u32,
    pub head_dim: u32,
    pub element_bytes: u32,
}

/// Byte ranges for one physical page in the independent K and V planes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PagePlaneRanges {
    pub key: std::ops::Range<u64>,
    pub value: std::ops::Range<u64>,
}

/// Byte offsets for one scalar element in the independent K and V planes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KvElementOffsets {
    pub key: u64,
    pub value: u64,
}

/// Invalid or unrepresentable page-major KV geometry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PagedKvLayoutError {
    ZeroDimension,
    PageOutOfRange,
    LayerOutOfRange,
    HeadOutOfRange,
    TokenOutOfRange,
    ChannelOutOfRange,
    ArithmeticOverflow,
}

impl PagedKvLayout {
    pub fn validate(self) -> Result<(), PagedKvLayoutError> {
        if self.physical_pages == 0
            || self.layers == 0
            || self.kv_heads == 0
            || self.head_dim == 0
            || self.element_bytes == 0
        {
            return Err(PagedKvLayoutError::ZeroDimension);
        }
        self.plane_bytes()?;
        Ok(())
    }

    /// Byte length of one complete K or V plane.
    pub fn plane_bytes(self) -> Result<u64, PagedKvLayoutError> {
        let values = [
            self.physical_pages as u64,
            self.layers as u64,
            self.kv_heads as u64,
            SCHEDULER_PAGE_TOKENS as u64,
            self.head_dim as u64,
            self.element_bytes as u64,
        ];
        values.into_iter().try_fold(1_u64, |total, value| {
            total
                .checked_mul(value)
                .ok_or(PagedKvLayoutError::ArithmeticOverflow)
        })
    }

    /// Total bytes for the separate K and V planes.
    pub fn total_bytes(self) -> Result<u64, PagedKvLayoutError> {
        self.plane_bytes()?
            .checked_mul(2)
            .ok_or(PagedKvLayoutError::ArithmeticOverflow)
    }

    /// Return the K and V byte ranges belonging to one physical page.
    pub fn page_ranges(self, physical_page: u32) -> Result<PagePlaneRanges, PagedKvLayoutError> {
        if physical_page >= self.physical_pages {
            return Err(PagedKvLayoutError::PageOutOfRange);
        }
        self.validate()?;
        let page_values = (self.layers as u64)
            .checked_mul(self.kv_heads as u64)
            .and_then(|v| v.checked_mul(SCHEDULER_PAGE_TOKENS as u64))
            .and_then(|v| v.checked_mul(self.head_dim as u64))
            .and_then(|v| v.checked_mul(self.element_bytes as u64))
            .ok_or(PagedKvLayoutError::ArithmeticOverflow)?;
        let start = (physical_page as u64)
            .checked_mul(page_values)
            .ok_or(PagedKvLayoutError::ArithmeticOverflow)?;
        let end = start
            .checked_add(page_values)
            .ok_or(PagedKvLayoutError::ArithmeticOverflow)?;
        let value_start = self
            .plane_bytes()?
            .checked_add(start)
            .ok_or(PagedKvLayoutError::ArithmeticOverflow)?;
        let value_end = self
            .plane_bytes()?
            .checked_add(end)
            .ok_or(PagedKvLayoutError::ArithmeticOverflow)?;
        Ok(PagePlaneRanges {
            key: start..end,
            value: value_start..value_end,
        })
    }

    /// Calculate scalar offsets for an engine-reported physical page and coordinates.
    pub fn element_offsets(
        self,
        physical_page: u32,
        layer: u32,
        kv_head: u32,
        token_in_page: u32,
        channel: u32,
    ) -> Result<KvElementOffsets, PagedKvLayoutError> {
        if physical_page >= self.physical_pages {
            return Err(PagedKvLayoutError::PageOutOfRange);
        }
        if layer >= self.layers {
            return Err(PagedKvLayoutError::LayerOutOfRange);
        }
        if kv_head >= self.kv_heads {
            return Err(PagedKvLayoutError::HeadOutOfRange);
        }
        if token_in_page >= SCHEDULER_PAGE_TOKENS {
            return Err(PagedKvLayoutError::TokenOutOfRange);
        }
        if channel >= self.head_dim {
            return Err(PagedKvLayoutError::ChannelOutOfRange);
        }
        self.validate()?;
        let linear = (physical_page as u64)
            .checked_mul(self.layers as u64)
            .and_then(|v| v.checked_add(layer as u64))
            .and_then(|v| v.checked_mul(self.kv_heads as u64))
            .and_then(|v| v.checked_add(kv_head as u64))
            .and_then(|v| v.checked_mul(SCHEDULER_PAGE_TOKENS as u64))
            .and_then(|v| v.checked_add(token_in_page as u64))
            .and_then(|v| v.checked_mul(self.head_dim as u64))
            .and_then(|v| v.checked_add(channel as u64))
            .ok_or(PagedKvLayoutError::ArithmeticOverflow)?;
        let index = linear
            .checked_mul(self.element_bytes as u64)
            .ok_or(PagedKvLayoutError::ArithmeticOverflow)?;
        let value = self
            .plane_bytes()?
            .checked_add(index)
            .ok_or(PagedKvLayoutError::ArithmeticOverflow)?;
        Ok(KvElementOffsets { key: index, value })
    }
}

#[cfg(test)]
mod paged_kv_layout_tests {
    use super::*;

    fn layout() -> PagedKvLayout {
        PagedKvLayout {
            physical_pages: 2,
            layers: 2,
            kv_heads: 1,
            head_dim: 2,
            element_bytes: 2,
        }
    }

    #[test]
    fn page_major_layout_uses_separate_k_and_v_planes() {
        let layout = layout();
        assert_eq!(layout.plane_bytes(), Ok(256));
        assert_eq!(layout.total_bytes(), Ok(512));
        assert_eq!(
            layout.element_offsets(0, 0, 0, 0, 0),
            Ok(KvElementOffsets { key: 0, value: 256 })
        );
        assert_eq!(
            layout.element_offsets(0, 1, 0, 0, 0),
            Ok(KvElementOffsets {
                key: 64,
                value: 320,
            })
        );
        assert_eq!(
            layout.element_offsets(1, 0, 0, 0, 0),
            Ok(KvElementOffsets {
                key: 128,
                value: 384,
            })
        );
    }

    #[test]
    fn page_ranges_are_disjoint_and_cover_each_page_plane() {
        let layout = layout();
        assert_eq!(
            layout.page_ranges(0),
            Ok(PagePlaneRanges {
                key: 0..128,
                value: 256..384,
            })
        );
        assert_eq!(
            layout.page_ranges(1),
            Ok(PagePlaneRanges {
                key: 128..256,
                value: 384..512,
            })
        );
    }

    #[test]
    fn rejects_every_out_of_range_coordinate() {
        let layout = layout();
        assert_eq!(
            layout.element_offsets(2, 0, 0, 0, 0),
            Err(PagedKvLayoutError::PageOutOfRange)
        );
        assert_eq!(
            layout.element_offsets(0, 2, 0, 0, 0),
            Err(PagedKvLayoutError::LayerOutOfRange)
        );
        assert_eq!(
            layout.element_offsets(0, 0, 1, 0, 0),
            Err(PagedKvLayoutError::HeadOutOfRange)
        );
        assert_eq!(
            layout.element_offsets(0, 0, 0, 16, 0),
            Err(PagedKvLayoutError::TokenOutOfRange)
        );
        assert_eq!(
            layout.element_offsets(0, 0, 0, 0, 2),
            Err(PagedKvLayoutError::ChannelOutOfRange)
        );
    }

    #[test]
    fn range_and_element_queries_reject_invalid_layouts() {
        let mut invalid = layout();
        invalid.element_bytes = 0;
        assert_eq!(
            invalid.page_ranges(0),
            Err(PagedKvLayoutError::ZeroDimension)
        );
        assert_eq!(
            invalid.element_offsets(0, 0, 0, 0, 0),
            Err(PagedKvLayoutError::ZeroDimension)
        );
    }

    #[test]
    fn rejects_zero_dimensions_and_arithmetic_overflow() {
        let mut invalid = layout();
        invalid.head_dim = 0;
        assert_eq!(invalid.validate(), Err(PagedKvLayoutError::ZeroDimension));

        let huge = PagedKvLayout {
            physical_pages: u32::MAX,
            layers: u32::MAX,
            kv_heads: u32::MAX,
            head_dim: u32::MAX,
            element_bytes: u32::MAX,
        };
        assert_eq!(huge.validate(), Err(PagedKvLayoutError::ArithmeticOverflow));
    }
}
