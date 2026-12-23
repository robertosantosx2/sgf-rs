//! Bounded, non-blocking handoff for copied engine-observer telemetry records.
//!
//! The producer never waits for the consumer. When the bounded queue is full, the
//! record is dropped and the shared counter is incremented. This module is an
//! offline transport primitive: it does not install a runtime hook or perform I/O.

use std::num::NonZeroUsize;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError};

use crate::{DecodeError, EventRecord, RECORD_SIZE};

/// Error returned when a queue cannot be configured.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QueueConfigError {
    /// A zero-capacity rendezvous channel is not accepted.
    ZeroCapacity,
}

/// Reason a telemetry record could not be published.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PublishError {
    /// The bounded queue has no free slot; the record was dropped.
    Full,
    /// The consumer has been dropped; the record was dropped.
    Disconnected,
}

/// Reason a consumer cannot continue receiving records.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ReceiveError {
    /// The producer has been dropped and no more records can arrive.
    Disconnected,
    /// A queued byte record failed the observer codec validation.
    InvalidRecord(DecodeError),
}

/// Producer side of the bounded telemetry queue.
pub struct EventProducer {
    sender: SyncSender<[u8; RECORD_SIZE]>,
    dropped: Arc<AtomicU64>,
}

/// Consumer side of the bounded telemetry queue.
pub struct EventConsumer {
    receiver: Receiver<[u8; RECORD_SIZE]>,
    dropped: Arc<AtomicU64>,
}

/// Creates a bounded queue with a non-blocking producer.
///
/// The capacity must be greater than zero. Publishing uses `try_send`; it never
/// waits for queue space or consumer progress.
///
/// # Errors
///
/// Returns [`QueueConfigError::ZeroCapacity`] when `capacity` is zero.
pub fn bounded_event_queue(
    capacity: usize,
) -> Result<(EventProducer, EventConsumer), QueueConfigError> {
    let capacity = NonZeroUsize::new(capacity).ok_or(QueueConfigError::ZeroCapacity)?;
    let (sender, receiver) = mpsc::sync_channel(capacity.get());
    let dropped = Arc::new(AtomicU64::new(0));
    Ok((
        EventProducer {
            sender,
            dropped: Arc::clone(&dropped),
        },
        EventConsumer { receiver, dropped },
    ))
}

impl EventProducer {
    /// Attempts to publish one copied record without blocking.
    ///
    /// # Errors
    ///
    /// Returns `Full` when the queue is full or `Disconnected` after the
    /// consumer has been dropped. Both cases increment the dropped counter.
    pub fn try_publish(&self, record: EventRecord) -> Result<(), PublishError> {
        match self.sender.try_send(record.encode()) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => {
                increment_saturating(&self.dropped);
                Err(PublishError::Full)
            }
            Err(TrySendError::Disconnected(_)) => {
                increment_saturating(&self.dropped);
                Err(PublishError::Disconnected)
            }
        }
    }

    /// Returns the cumulative number of records that could not be published.
    #[must_use]
    pub fn dropped_count(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

impl EventConsumer {
    /// Receives one record without waiting.
    ///
    /// Returns `Ok(None)` when the queue is currently empty.
    ///
    /// # Errors
    ///
    /// Returns `Disconnected` after the producer is dropped and the queue drains,
    /// or `InvalidRecord` if codec validation rejects a queued record.
    pub fn try_receive(&self) -> Result<Option<EventRecord>, ReceiveError> {
        match self.receiver.try_recv() {
            Ok(bytes) => EventRecord::decode(&bytes)
                .map(Some)
                .map_err(ReceiveError::InvalidRecord),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(ReceiveError::Disconnected),
        }
    }

    /// Returns the cumulative number of records that could not be published.
    #[must_use]
    pub fn dropped_count(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

fn increment_saturating(counter: &AtomicU64) {
    let _ = counter.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
        Some(value.saturating_add(1))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EventKind, WorkKind};

    fn record(sequence: u64) -> EventRecord {
        EventRecord {
            event_kind: EventKind::ArenaCapacityObserved,
            work_kind: WorkKind::None,
            arena_generation: 7,
            event_sequence: sequence,
            request_key: 11,
            slot: u32::MAX,
            slot_version: 0,
            position: 0,
            token_count: 0,
            result: 3,
            free_pages: 42,
        }
    }

    #[test]
    fn zero_capacity_is_rejected() {
        assert_eq!(
            bounded_event_queue(0).err(),
            Some(QueueConfigError::ZeroCapacity)
        );
    }

    #[test]
    fn records_round_trip_without_blocking() {
        let (producer, consumer) = bounded_event_queue(2).expect("valid capacity");
        producer.try_publish(record(1)).expect("queue has capacity");
        assert_eq!(consumer.try_receive(), Ok(Some(record(1))));
        assert_eq!(consumer.try_receive(), Ok(None));
        assert_eq!(producer.dropped_count(), 0);
    }

    #[test]
    fn full_queue_drops_and_counts_without_waiting() {
        let (producer, consumer) = bounded_event_queue(1).expect("valid capacity");
        producer.try_publish(record(1)).expect("queue has capacity");
        assert_eq!(producer.try_publish(record(2)), Err(PublishError::Full));
        assert_eq!(producer.dropped_count(), 1);
        assert_eq!(consumer.dropped_count(), 1);
        assert_eq!(consumer.try_receive(), Ok(Some(record(1))));
        producer.try_publish(record(3)).expect("space was released");
        assert_eq!(consumer.try_receive(), Ok(Some(record(3))));
    }

    #[test]
    fn disconnected_consumer_counts_dropped_record() {
        let (producer, consumer) = bounded_event_queue(1).expect("valid capacity");
        drop(consumer);
        assert_eq!(
            producer.try_publish(record(1)),
            Err(PublishError::Disconnected)
        );
        assert_eq!(producer.dropped_count(), 1);
    }

    #[test]
    fn disconnected_producer_is_reported_after_drain() {
        let (producer, consumer) = bounded_event_queue(1).expect("valid capacity");
        producer.try_publish(record(1)).expect("queue has capacity");
        drop(producer);
        assert_eq!(consumer.try_receive(), Ok(Some(record(1))));
        assert_eq!(consumer.try_receive(), Err(ReceiveError::Disconnected));
    }
}
