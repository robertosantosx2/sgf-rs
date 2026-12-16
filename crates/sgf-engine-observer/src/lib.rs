//! Safe offline codec and deterministic replay for engine-observer telemetry.
use std::collections::BTreeSet;

pub const ABI_VERSION: u16 = 1;
pub const RECORD_SIZE: usize = 68;
pub const NO_SLOT: u32 = u32::MAX;

pub mod queue;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u16)]
pub enum EventKind {
    ArenaCreated = 1,
    ArenaDestroyed = 2,
    RequestAdmitted = 3,
    PrefixMatched = 4,
    PrefixPublished = 5,
    WorkPlanned = 6,
    WorkCompleted = 7,
    SlotMutated = 8,
    SlotReleased = 9,
    CacheEvictionObserved = 10,
    ArenaCapacityObserved = 11,
}

impl TryFrom<u16> for EventKind {
    type Error = DecodeError;

    fn try_from(value: u16) -> Result<Self, Self::Error> {
        match value {
            1 => Ok(Self::ArenaCreated),
            2 => Ok(Self::ArenaDestroyed),
            3 => Ok(Self::RequestAdmitted),
            4 => Ok(Self::PrefixMatched),
            5 => Ok(Self::PrefixPublished),
            6 => Ok(Self::WorkPlanned),
            7 => Ok(Self::WorkCompleted),
            8 => Ok(Self::SlotMutated),
            9 => Ok(Self::SlotReleased),
            10 => Ok(Self::CacheEvictionObserved),
            11 => Ok(Self::ArenaCapacityObserved),
            other => Err(DecodeError::UnknownEventKind(other)),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
#[repr(u16)]
pub enum WorkKind {
    None = 0,
    Prefill = 1,
    Decode = 2,
}

impl TryFrom<u16> for WorkKind {
    type Error = DecodeError;

    fn try_from(value: u16) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::None),
            1 => Ok(Self::Prefill),
            2 => Ok(Self::Decode),
            other => Err(DecodeError::UnknownWorkKind(other)),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EventRecord {
    pub event_kind: EventKind,
    pub work_kind: WorkKind,
    pub arena_generation: u64,
    pub event_sequence: u64,
    pub request_key: u64,
    pub slot: u32,
    pub slot_version: u64,
    pub position: u32,
    pub token_count: u32,
    pub result: i64,
    pub free_pages: u32,
}

impl EventRecord {
    pub fn encode(self) -> [u8; RECORD_SIZE] {
        let mut bytes = [0_u8; RECORD_SIZE];
        let mut offset = 0;
        write_u16(&mut bytes, &mut offset, ABI_VERSION);
        write_u16(&mut bytes, &mut offset, RECORD_SIZE as u16);
        write_u16(&mut bytes, &mut offset, self.event_kind as u16);
        write_u16(&mut bytes, &mut offset, 0);
        write_u64(&mut bytes, &mut offset, self.arena_generation);
        write_u64(&mut bytes, &mut offset, self.event_sequence);
        write_u64(&mut bytes, &mut offset, self.request_key);
        write_u32(&mut bytes, &mut offset, self.slot);
        write_u64(&mut bytes, &mut offset, self.slot_version);
        write_u32(&mut bytes, &mut offset, self.position);
        write_u32(&mut bytes, &mut offset, self.token_count);
        write_u64(&mut bytes, &mut offset, self.result as u64);
        write_u32(&mut bytes, &mut offset, self.free_pages);
        write_u16(&mut bytes, &mut offset, self.work_kind as u16);
        write_u16(&mut bytes, &mut offset, 0);
        debug_assert_eq!(offset, RECORD_SIZE);
        bytes
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        if bytes.len() != RECORD_SIZE {
            return Err(DecodeError::WrongSize {
                expected: RECORD_SIZE,
                actual: bytes.len(),
            });
        }
        let mut offset = 0;
        let version = read_u16(bytes, &mut offset);
        if version != ABI_VERSION {
            return Err(DecodeError::UnsupportedVersion(version));
        }
        let size = read_u16(bytes, &mut offset) as usize;
        if size != RECORD_SIZE {
            return Err(DecodeError::WrongRecordSize(size));
        }
        let event_kind = EventKind::try_from(read_u16(bytes, &mut offset))?;
        let flags = read_u16(bytes, &mut offset);
        if flags != 0 {
            return Err(DecodeError::NonZeroFlags(flags));
        }
        let arena_generation = read_u64(bytes, &mut offset);
        let event_sequence = read_u64(bytes, &mut offset);
        let request_key = read_u64(bytes, &mut offset);
        let slot = read_u32(bytes, &mut offset);
        let slot_version = read_u64(bytes, &mut offset);
        let position = read_u32(bytes, &mut offset);
        let token_count = read_u32(bytes, &mut offset);
        let result = read_u64(bytes, &mut offset) as i64;
        let free_pages = read_u32(bytes, &mut offset);
        let work_kind = WorkKind::try_from(read_u16(bytes, &mut offset))?;
        let reserved = read_u16(bytes, &mut offset);
        if reserved != 0 {
            return Err(DecodeError::NonZeroReserved(reserved));
        }
        let work_event = matches!(
            event_kind,
            EventKind::WorkPlanned | EventKind::WorkCompleted
        );
        if work_event && work_kind == WorkKind::None {
            return Err(DecodeError::MissingWorkKind);
        }
        if !work_event && work_kind != WorkKind::None {
            return Err(DecodeError::UnexpectedWorkKind(work_kind));
        }
        Ok(Self {
            event_kind,
            work_kind,
            arena_generation,
            event_sequence,
            request_key,
            slot,
            slot_version,
            position,
            token_count,
            result,
            free_pages,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DecodeError {
    WrongSize { expected: usize, actual: usize },
    UnsupportedVersion(u16),
    WrongRecordSize(usize),
    UnknownEventKind(u16),
    UnknownWorkKind(u16),
    NonZeroFlags(u16),
    NonZeroReserved(u16),
    MissingWorkKind,
    UnexpectedWorkKind(WorkKind),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ReplayError {
    ArenaAlreadyActive,
    ArenaNotActive,
    StaleGeneration { expected: u64, actual: u64 },
    GenerationDidNotAdvance { previous: u64, next: u64 },
    NonMonotonicSequence { previous: u64, next: u64 },
    InvalidWorkIdentity,
    UnmatchedCompletion,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
struct WorkIdentity {
    slot: u32,
    version: u64,
    position: u32,
    count: u32,
    kind: WorkKind,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ReplayState {
    active_generation: Option<u64>,
    last_generation: Option<u64>,
    last_sequence: Option<u64>,
    pending_work: BTreeSet<WorkIdentity>,
    pub records_seen: u64,
    pub work_planned: u64,
    pub work_completed: u64,
    pub dropped_or_rejected: u64,
}

impl ReplayState {
    pub fn active_generation(&self) -> Option<u64> {
        self.active_generation
    }

    pub fn pending_work(&self) -> usize {
        self.pending_work.len()
    }

    pub fn reject(&mut self) {
        self.dropped_or_rejected = self.dropped_or_rejected.saturating_add(1);
    }

    pub fn apply(&mut self, record: EventRecord) -> Result<(), ReplayError> {
        if record.event_kind == EventKind::ArenaCreated {
            if self.active_generation.is_some() {
                return Err(ReplayError::ArenaAlreadyActive);
            }
            if let Some(previous) = self.last_generation
                && record.arena_generation <= previous
            {
                return Err(ReplayError::GenerationDidNotAdvance {
                    previous,
                    next: record.arena_generation,
                });
            }
        } else {
            let Some(expected) = self.active_generation else {
                return Err(ReplayError::ArenaNotActive);
            };
            if record.arena_generation != expected {
                return Err(ReplayError::StaleGeneration {
                    expected,
                    actual: record.arena_generation,
                });
            }
        }
        if record.event_kind != EventKind::ArenaCreated
            && let Some(previous) = self.last_sequence
            && record.event_sequence <= previous
        {
            return Err(ReplayError::NonMonotonicSequence {
                previous,
                next: record.event_sequence,
            });
        }
        match record.event_kind {
            EventKind::ArenaCreated => {
                self.active_generation = Some(record.arena_generation);
                self.last_generation = Some(record.arena_generation);
                self.pending_work.clear();
            }
            EventKind::ArenaDestroyed => {
                self.active_generation = None;
                self.pending_work.clear();
            }
            EventKind::WorkPlanned | EventKind::WorkCompleted => {
                if record.slot == NO_SLOT
                    || record.slot_version == 0
                    || record.token_count == 0
                    || record.work_kind == WorkKind::None
                {
                    return Err(ReplayError::InvalidWorkIdentity);
                }
                let identity = WorkIdentity {
                    slot: record.slot,
                    version: record.slot_version,
                    position: record.position,
                    count: record.token_count,
                    kind: record.work_kind,
                };
                if record.event_kind == EventKind::WorkPlanned {
                    self.pending_work.insert(identity);
                    self.work_planned = self.work_planned.saturating_add(1);
                } else if !self.pending_work.remove(&identity) {
                    return Err(ReplayError::UnmatchedCompletion);
                } else {
                    self.work_completed = self.work_completed.saturating_add(1);
                }
            }
            EventKind::SlotMutated | EventKind::SlotReleased if record.slot != NO_SLOT => {
                self.pending_work.retain(|work| work.slot != record.slot);
            }
            _ => {}
        }
        self.last_sequence = Some(record.event_sequence);
        self.records_seen = self.records_seen.saturating_add(1);
        Ok(())
    }
}

fn write_u16(bytes: &mut [u8], offset: &mut usize, value: u16) {
    bytes[*offset..*offset + 2].copy_from_slice(&value.to_le_bytes());
    *offset += 2;
}

fn write_u32(bytes: &mut [u8], offset: &mut usize, value: u32) {
    bytes[*offset..*offset + 4].copy_from_slice(&value.to_le_bytes());
    *offset += 4;
}

fn write_u64(bytes: &mut [u8], offset: &mut usize, value: u64) {
    bytes[*offset..*offset + 8].copy_from_slice(&value.to_le_bytes());
    *offset += 8;
}

fn read_u16(bytes: &[u8], offset: &mut usize) -> u16 {
    let value = u16::from_le_bytes([bytes[*offset], bytes[*offset + 1]]);
    *offset += 2;
    value
}

fn read_u32(bytes: &[u8], offset: &mut usize) -> u32 {
    let value = u32::from_le_bytes(
        bytes[*offset..*offset + 4]
            .try_into()
            .expect("fixed-size record"),
    );
    *offset += 4;
    value
}

fn read_u64(bytes: &[u8], offset: &mut usize) -> u64 {
    let value = u64::from_le_bytes(
        bytes[*offset..*offset + 8]
            .try_into()
            .expect("fixed-size record"),
    );
    *offset += 8;
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(event_kind: EventKind, sequence: u64) -> EventRecord {
        EventRecord {
            event_kind,
            work_kind: WorkKind::None,
            arena_generation: 7,
            event_sequence: sequence,
            request_key: 9,
            slot: NO_SLOT,
            slot_version: 0,
            position: 0,
            token_count: 0,
            result: 0,
            free_pages: u32::MAX,
        }
    }

    #[test]
    fn golden_record_round_trips_as_little_endian() {
        let value = EventRecord {
            event_kind: EventKind::WorkPlanned,
            work_kind: WorkKind::Decode,
            arena_generation: 0x0102_0304_0506_0708,
            event_sequence: 9,
            request_key: 10,
            slot: 3,
            slot_version: 11,
            position: 16,
            token_count: 4,
            result: -2,
            free_pages: 17,
        };
        let bytes = value.encode();
        assert_eq!(&bytes[..4], &[1, 0, 68, 0]);
        assert_eq!(EventRecord::decode(&bytes), Ok(value));
    }

    #[test]
    fn rejects_wrong_record_lengths() {
        let bytes = record(EventKind::ArenaCreated, 1).encode();
        assert!(matches!(
            EventRecord::decode(&bytes[..67]),
            Err(DecodeError::WrongSize { .. })
        ));
        let mut extended = bytes.to_vec();
        extended.push(0);
        assert!(matches!(
            EventRecord::decode(&extended),
            Err(DecodeError::WrongSize { .. })
        ));
    }

    #[test]
    fn rejects_invalid_header_enum_flags_and_reserved_bits() {
        let base = record(EventKind::ArenaCreated, 1).encode();
        let mut bytes = base;
        bytes[0] = 2;
        assert_eq!(
            EventRecord::decode(&bytes),
            Err(DecodeError::UnsupportedVersion(2))
        );
        let mut bytes = base;
        bytes[2] = 67;
        assert_eq!(
            EventRecord::decode(&bytes),
            Err(DecodeError::WrongRecordSize(67))
        );
        let mut bytes = base;
        bytes[4..6].copy_from_slice(&99_u16.to_le_bytes());
        assert_eq!(
            EventRecord::decode(&bytes),
            Err(DecodeError::UnknownEventKind(99))
        );
        let mut bytes = base;
        bytes[6] = 1;
        assert_eq!(
            EventRecord::decode(&bytes),
            Err(DecodeError::NonZeroFlags(1))
        );
        let mut bytes = base;
        bytes[66] = 1;
        assert_eq!(
            EventRecord::decode(&bytes),
            Err(DecodeError::NonZeroReserved(1))
        );
        let mut bytes = base;
        bytes[64..66].copy_from_slice(&9_u16.to_le_bytes());
        assert_eq!(
            EventRecord::decode(&bytes),
            Err(DecodeError::UnknownWorkKind(9))
        );
    }

    #[test]
    fn work_kind_is_required_for_both_work_events_only() {
        let planned = record(EventKind::WorkPlanned, 1).encode();
        assert_eq!(
            EventRecord::decode(&planned),
            Err(DecodeError::MissingWorkKind)
        );
        let mut completed = record(EventKind::WorkCompleted, 2);
        completed.work_kind = WorkKind::Prefill;
        assert!(EventRecord::decode(&completed.encode()).is_ok());
        let mut unrelated = record(EventKind::PrefixMatched, 3);
        unrelated.work_kind = WorkKind::Prefill;
        assert_eq!(
            EventRecord::decode(&unrelated.encode()),
            Err(DecodeError::UnexpectedWorkKind(WorkKind::Prefill))
        );
    }

    #[test]
    fn replay_rejects_stale_generation_and_non_monotonic_sequence() {
        let mut state = ReplayState::default();
        state.apply(record(EventKind::ArenaCreated, 1)).unwrap();
        state
            .apply(record(EventKind::ArenaCapacityObserved, 2))
            .unwrap();
        assert_eq!(
            state.apply(record(EventKind::ArenaCapacityObserved, 2)),
            Err(ReplayError::NonMonotonicSequence {
                previous: 2,
                next: 2,
            })
        );
        let mut stale = record(EventKind::ArenaCapacityObserved, 3);
        stale.arena_generation = 6;
        assert_eq!(
            state.apply(stale),
            Err(ReplayError::StaleGeneration {
                expected: 7,
                actual: 6,
            })
        );
        assert_eq!(state.records_seen, 2);
    }

    #[test]
    fn completion_requires_exact_work_identity() {
        let mut state = ReplayState::default();
        state.apply(record(EventKind::ArenaCreated, 1)).unwrap();
        let mut planned = record(EventKind::WorkPlanned, 2);
        planned.work_kind = WorkKind::Prefill;
        planned.slot = 4;
        planned.slot_version = 12;
        planned.token_count = 8;
        state.apply(planned).unwrap();
        let mut wrong = planned;
        wrong.event_kind = EventKind::WorkCompleted;
        wrong.event_sequence = 3;
        wrong.slot_version = 13;
        assert_eq!(state.apply(wrong), Err(ReplayError::UnmatchedCompletion));
        let mut completed = planned;
        completed.event_kind = EventKind::WorkCompleted;
        completed.event_sequence = 4;
        state.apply(completed).unwrap();
        assert_eq!(state.pending_work(), 0);
        assert_eq!(state.work_planned, 1);
        assert_eq!(state.work_completed, 1);
    }

    #[test]
    fn mutation_invalidates_pending_work_for_slot() {
        let mut state = ReplayState::default();
        state.apply(record(EventKind::ArenaCreated, 1)).unwrap();
        let mut planned = record(EventKind::WorkPlanned, 2);
        planned.work_kind = WorkKind::Decode;
        planned.slot = 2;
        planned.slot_version = 5;
        planned.token_count = 1;
        state.apply(planned).unwrap();
        let mut mutation = record(EventKind::SlotMutated, 3);
        mutation.slot = 2;
        state.apply(mutation).unwrap();
        planned.event_kind = EventKind::WorkCompleted;
        planned.event_sequence = 4;
        assert_eq!(state.apply(planned), Err(ReplayError::UnmatchedCompletion));
    }

    #[test]
    fn destroy_and_recreate_fence_old_generation() {
        let mut state = ReplayState::default();
        state.apply(record(EventKind::ArenaCreated, 1)).unwrap();
        state.apply(record(EventKind::ArenaDestroyed, 2)).unwrap();
        let mut recreated = record(EventKind::ArenaCreated, 1);
        recreated.arena_generation = 8;
        state.apply(recreated).unwrap();
        let old = record(EventKind::ArenaCapacityObserved, 2);
        assert_eq!(
            state.apply(old),
            Err(ReplayError::StaleGeneration {
                expected: 8,
                actual: 7,
            })
        );
        let mut current = old;
        current.arena_generation = 8;
        assert_eq!(state.apply(current), Ok(()));
    }

    #[test]
    fn rejected_input_only_increments_loss_counter() {
        let mut state = ReplayState::default();
        state.reject();
        assert_eq!(state.dropped_or_rejected, 1);
        assert_eq!(state.records_seen, 0);
        assert_eq!(state.active_generation(), None);
    }
}
