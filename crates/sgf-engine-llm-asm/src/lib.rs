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
