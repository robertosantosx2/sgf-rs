# Architecture and invariants

## Data flow

Ingested source records enter the bounded exact recent window. Evicted records are candidates for durable append to the orbital store. Recall reads exact records and reports their fidelity. The first implementation does not feed records into model attention.

## Invariants

1. Token ranges are non-empty half-open intervals.
2. Session IDs are non-empty, bounded and contain no control characters.
3. Recent-window record and payload-byte limits are always respected after a successful push.
4. An oversized record or byte-accounting overflow is rejected before the window is mutated.
5. The orbital store never silently truncates or repairs a malformed tail.
6. Each stored frame is versioned by the file header and checked before it is returned.
7. Truncated storage bytes are classified as corruption; non-EOF filesystem failures remain I/O errors.
8. A failed append attempts to restore the previous file length; this does not promise recovery after sudden process termination or power loss.
9. Approximate/summary fidelity labels remain distinct from exact source.
10. Payload-byte metrics do not claim to represent process RSS or VRAM.
11. Successful semantic-field ingests preserve total represented mass and provenance while respecting fixed slot capacity.
12. A mass-overflow rejection occurs before field mutation.

## Trust boundaries

Payloads are opaque bytes. The store validates framing, UTF-8 session identifiers, ranges and checksums, but does not authenticate writers or encrypt data. Treat store files as untrusted input. Concurrent writers from separate processes are not coordinated.
