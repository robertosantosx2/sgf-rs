# Phase 2 deterministic replay event contract

Status: implementation contract; not a claim that the event-driven simulator is complete.

## Purpose

Define a versioned, deterministic input format for replaying multi-session KV residency traces. Events describe logical requests and block lifecycle operations. The simulator remains responsible for policy decisions; traces must not encode the policy's answer.

## Canonical JSONL envelope

Each line is one event. UTF-8, one JSON object per line, no blank lines. Object keys are serialized in lexical order when producing canonical artifacts. Integer fields are unsigned decimal integers; timestamps are logical ticks, not wall-clock measurements.

```json
{
  "schema_version": 1,
  "event_id": "evt-000001",
  "sequence": 1,
  "tick": 1,
  "session_id": "session-a",
  "instance_id": 0,
  "kind": "request",
  "payload": {
    "request_id": "req-0001",
    "block_ids": ["block-1", "block-2"]
  }
}
```

## Event kinds

- `request`: request arrival with an ordered prompt block list.
- `block_created`: a logical block becomes eligible for residency.
- `block_released`: the trace declares a block no longer live.
- `session_closed`: no later request may reference that session.
- `checkpoint`: optional assertion point for deterministic state snapshots.

The initial implementation should support `request` and `block_released`; other kinds remain reserved until their state semantics and validation are implemented.

## Determinism and validation invariants

1. `event_id` is unique within one trace.
2. `sequence` is unique, strictly positive, and defines total replay order. Input file order is not authoritative.
3. `tick` is non-decreasing after sequence ordering; equal ticks are allowed and sequence breaks ties.
4. Every request references a known session and instance; identifiers are non-empty.
5. A request's `block_ids` preserve prompt order. Duplicate block IDs in one request are invalid.
6. Release of an unknown block is a typed replay error, not a silent no-op.
7. Replaying the same validated event bytes, configuration, simulator version, and policy must produce byte-identical canonical metrics and snapshots.
8. Overflow in counters, capacities, byte accounting, or logical clocks is an error; saturating arithmetic must not silently change experiment outcomes.
9. Invalid traces fail before mutating simulator state.
10. Trace hash, schema hash, config hash, and simulator commit SHA accompany every result.

## Configuration and experiment separation

A replay configuration declares independent dimensions:

- capacity budgets by RAM, VRAM, and storage bytes;
- instance and session topology;
- policy: LRU, LFU, sliding-window, SGF, or exact-KV-compatible;
- coordination mode: local or CoRE/APP;
- KVarN parameters;
- QSA parameters.

Do not combine CoRE/APP, KVarN, and QSA into one opaque policy switch. Each is an independent axis and must be ablatable.

## Required output

A result bundle contains:

- schema and trace SHA-256;
- canonical configuration and configuration SHA-256;
- simulator commit SHA and toolchain version;
- per-policy request, prefix-hit, recompute, eviction, and resident-byte metrics;
- current and peak bytes per resource tier;
- per-event snapshots when checkpointing is enabled;
- explicit validation errors and the first offending event ID.

## Required tests before implementation is accepted

- duplicate event IDs and sequence numbers are rejected;
- out-of-order input is sorted by sequence deterministically;
- equal ticks are ordered by sequence;
- malformed payloads and duplicate request block IDs are rejected;
- unknown releases fail without changing state;
- integer overflow is reported;
- same input/config produces byte-identical output;
- one-at-a-time ablations isolate policy, CoRE/APP, KVarN, and QSA effects.

## Scope boundary

This contract does not define real GPU transfer timing, physical allocator behavior, model inference, concurrent scheduling, or measured KV savings. Those require separate runtime instrumentation and evidence.
