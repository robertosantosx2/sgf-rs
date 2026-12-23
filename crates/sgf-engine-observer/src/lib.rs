//! Safe offline codec and deterministic replay for engine-observer telemetry.
//!
//! The fixed-width record is a little-endian, pointer-free observation format. It does not
//! transfer ownership of scheduler or KV resources and does not provide a transport.
use std::collections::BTreeSet;

/// Version encoded in bytes `0..2` of every observer record.
pub const ABI_VERSION: u16 = 1;
/// Exact encoded record length in bytes. Decoding rejects both shorter and longer slices.
pub const RECORD_SIZE: usize = 68;
/// Sentinel indicating that an event is not associated with a scheduler slot.
pub const NO_SLOT: u32 = u32::MAX;

pub mod queue;

/// Stable numeric event tags stored in the record's `event_kind` field (little-endian `u16`).
///
/// Values are part of ABI version 1 and must not be reassigned.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u16)]
/// Identifies the lifecycle or scheduler event encoded in an observer record.
pub enum EventKind {
    /// A new arena generation became active.
    ArenaCreated = 1,
    /// The active arena was destroyed and pending work was discarded.
    ArenaDestroyed = 2,
    /// A request was admitted by the engine.
    RequestAdmitted = 3,
    /// The engine matched a request prefix against existing cache state.
    PrefixMatched = 4,
    /// The engine published a reusable prefix.
    PrefixPublished = 5,
    /// Scheduler work was planned; the exact work identity becomes pending.
    WorkPlanned = 6,
    /// Previously planned scheduler work completed with the same identity.
    WorkCompleted = 7,
    /// A slot mutation invalidated pending work associated with that slot.
    SlotMutated = 8,
    /// A slot was released and its pending work was invalidated.
    SlotReleased = 9,
    /// The observer reported a cache eviction; this is telemetry, not an eviction command.
    CacheEvictionObserved = 10,
    /// The observer sampled the arena's available page capacity.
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

/// Scheduler operation category encoded in the record's final work-kind field.
///
/// Non-work events must use [`WorkKind::None`]. Work-planned and work-completed events must
/// identify either prefill or decode work.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
#[repr(u16)]
/// Identifies the scheduler work class associated with an observer record.
pub enum WorkKind {
    /// The event does not describe scheduler work.
    None = 0,
    /// Prompt-prefill work.
    Prefill = 1,
    /// Autoregressive decode work.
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

/// One decoded observer record, represented independently of its byte encoding.
///
/// All integer fields use little-endian encoding. Byte offsets are: ABI version `0..2`,
/// record size `2..4`, event kind `4..6`, flags `6..8`, arena generation `8..16`,
/// event sequence `16..24`, request key `24..32`, slot `32..36`, slot version `36..44`,
/// position `44..48`, token count `48..52`, result `52..60`, free pages `60..64`,
/// work kind `64..66`, and reserved bits `66..68`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EventRecord {
    /// Event tag. Determines the interpretation of the other fields.
    pub event_kind: EventKind,
    /// Work category; required for work events and [`WorkKind::None`] otherwise.
    pub work_kind: WorkKind,
    /// Monotonically increasing arena/process generation; zero is not valid at replay.
    pub arena_generation: u64,
    /// Strictly increasing event sequence within the arena generation.
    pub event_sequence: u64,
    /// Opaque request correlation key chosen by the observing engine; not a slot identifier.
    pub request_key: u64,
    /// Scheduler slot index, or [`NO_SLOT`] when no slot applies.
    pub slot: u32,
    /// Scheduler slot version observed for this event; zero is allowed for non-work events.
    pub slot_version: u64,
    /// Token position associated with the work or observation.
    pub position: u32,
    /// Number of tokens associated with the work; must be non-zero for work events.
    pub token_count: u32,
    /// Signed engine result/status value. Its domain is defined by the producer for each event.
    pub result: i64,
    /// Free-page count, or `u32::MAX` when the producer has no capacity sample.
    pub free_pages: u32,
}

impl EventRecord {
    /// Encodes this record into its fixed 68-byte ABI-v1 little-endian representation.
    ///
    /// Reserved/flags fields are always written as zero. The caller must supply a semantically
    /// valid record; structural validation is performed by [`Self::decode`].
    #[must_use]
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

    /// Decodes and structurally validates one fixed-width ABI record.
    ///
    /// # Errors
    ///
    /// Returns [`DecodeError`] for an incorrect length or header, unknown enum values,
    /// non-zero flags/reserved bits, or an invalid relationship between event and work kind.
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

/// Structural failures returned while decoding an observer record.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DecodeError {
    /// Input slice length differs from [`RECORD_SIZE`].
    WrongSize {
        /// Required fixed record size in bytes.
        expected: usize,
        /// Actual input length in bytes.
        actual: usize,
    },
    /// Header ABI version is not supported by this decoder.
    UnsupportedVersion(u16),
    /// Encoded record-size field does not equal [`RECORD_SIZE`].
    WrongRecordSize(usize),
    /// Event tag is not defined by this ABI version.
    UnknownEventKind(u16),
    /// Work-kind tag is not defined by this ABI version.
    UnknownWorkKind(u16),
    /// Reserved flags field at bytes `6..8` is non-zero.
    NonZeroFlags(u16),
    /// Reserved field at bytes `66..68` is non-zero.
    NonZeroReserved(u16),
    /// A work event uses [`WorkKind::None`].
    MissingWorkKind,
    /// A non-work event specifies a work category.
    UnexpectedWorkKind(WorkKind),
}

/// Lifecycle or work-correlation failures returned by [`ReplayState::apply`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ReplayError {
    /// An arena-created event arrived while another generation is active.
    ArenaAlreadyActive,
    /// A non-creation event arrived without an active arena.
    ArenaNotActive,
    /// Event generation differs from the active generation.
    StaleGeneration {
        /// Generation currently active in the replay state.
        expected: u64,
        /// Generation carried by the rejected event.
        actual: u64,
    },
    /// A newly created generation is not greater than the last generation.
    GenerationDidNotAdvance {
        /// Previously accepted arena generation.
        previous: u64,
        /// Proposed generation that did not advance.
        next: u64,
    },
    /// Event sequence is not strictly greater than the previous accepted sequence.
    NonMonotonicSequence {
        /// Last accepted event sequence.
        previous: u64,
        /// Rejected event sequence.
        next: u64,
    },
    /// Work event has a sentinel slot, zero slot version, zero token count, or no work kind.
    InvalidWorkIdentity,
    /// A work-completed event does not match a pending work identity exactly.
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

/// Deterministic in-memory validator for arena generations, event order and work pairing.
///
/// This state is an offline observer model; it does not schedule work or control an engine.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ReplayState {
    active_generation: Option<u64>,
    last_generation: Option<u64>,
    last_sequence: Option<u64>,
    pending_work: BTreeSet<WorkIdentity>,
    /// Number of records successfully accepted by [`Self::apply`].
    pub records_seen: u64,
    /// Number of accepted work-planned events.
    pub work_planned: u64,
    /// Number of accepted completions matched to pending work.
    pub work_completed: u64,
    /// Number of records explicitly rejected through [`Self::reject`].
    pub dropped_or_rejected: u64,
}

impl ReplayState {
    /// Returns the active arena generation, or `None` when no arena is active.
    #[must_use]
    pub fn active_generation(&self) -> Option<u64> {
        self.active_generation
    }

    /// Returns the number of planned work identities awaiting completion.
    #[must_use]
    pub fn pending_work(&self) -> usize {
        self.pending_work.len()
    }

    /// Increments the saturating counter for a record dropped/rejected by an outer queue/adapter.
    ///
    /// This does not change arena state, sequence tracking, or accepted-record counters.
    pub fn reject(&mut self) {
        self.dropped_or_rejected = self.dropped_or_rejected.saturating_add(1);
    }

    /// Validates and applies one decoded event to the replay state.
    ///
    /// Accepted event sequences must be strictly increasing within a generation. Arena creation
    /// must advance the generation; work completion must match slot, version, position, count and
    /// work kind of a pending plan. Slot mutation/release invalidates pending work for that slot.
    ///
    /// # Errors
    ///
    /// Returns [`ReplayError`] when the arena lifecycle, generation, sequence, or work identity
    /// is invalid. A rejected record does not increment `records_seen` or advance the sequence.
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
