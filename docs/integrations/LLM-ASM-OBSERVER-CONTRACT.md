# LLM.asm observer-only adapter contract

**Status:** implementation-ready design draft; no runtime hook or transport is implemented.
**Target candidate:** `robertosantosx2/llm.asm` PR #14, head
`a4f3a0edd66be6c8e1e818536c8a30ab4b51802a`.
**Prerequisite:** PR #14 must be reviewed and merged (or an equivalent scheduler ABI must be pinned) before a native adapter is built.

## 1. Scope and hard boundary

The first adapter is telemetry-only. It observes calls made by the inference executor to the paged scheduler and emits copied metadata records for SGF-RS. It MUST NOT:

- allocate, free, copy, relocate, pin, unpin, or mutate KV pages;
- call `sb_evict`, `sb_extend`, `sb_truncate`, `sb_clone`, `sb_release`, or any other scheduler mutator on SGF's behalf;
- retain or export `sb_kv` pointers, arena pointers, or pointers into scheduler-owned structures;
- block scheduler progress on SGF policy, storage, IPC, or logging;
- treat an APP victim ranking as an eviction command or a CoRE ownership claim.

The scheduler remains the sole owner of its arena, slot/page references, radix tree, and physical reclamation. SGF is a read-only observer and policy shadow.

## 2. Pinned ABI facts

The candidate scheduler ABI declares Linux x86-64 System V and these public operations:

- lifecycle: `sb_create`, `sb_destroy`;
- slot state: `sb_length`, `sb_admit`, `sb_release`, `sb_extend`, `sb_truncate`, `sb_clone`;
- prefix cache: `sb_publish`, `sb_match`, `sb_evict`;
- work: `sb_plan`, `sb_complete`;
- speculative verification: `sb_verify_tree`, `sb_verify_sample`;
- read-only observations: `sb_free_blocks`, `sb_token`, `sb_kv`.

The page granularity is 16 tokens. Each work row contains `slot`, `kind`, `pos`, `count`, and `version`. Slot version fences stale work after mutation/reuse. `sb_match` returns the matched prefix length; `sb_publish` returns the retained prefix length; `sb_evict` returns the number of physical pages reclaimed (0 or 1). The arena is single-mutation-owner, and borrowed KV reads must finish before that owner mutates the arena.

The ABI exposes opaque per-token KV width, not a semantic tensor layout. It does not expose a public page-pin query, radix-edge-to-page enumeration, exact eviction victim identity, or a stable session identifier. The observer must not infer these missing facts from private structure offsets.

## 3. Placement of the observer

Instrument the executor-side call sites, not the scheduler's internal hot path. The wrapper records an event only after the corresponding scheduler call returns. It copies scalar results and work-row fields into an independent event buffer.

Recommended flow:

1. Executor calls the native scheduler exactly as before.
2. Executor-side wrapper copies the call result and relevant scalar inputs into a bounded event record.
3. A non-blocking producer publishes the record to a bounded queue.
4. A separate consumer serializes records to the SGF process/control channel.
5. Queue overflow increments a local dropped-event counter; it never stalls or changes scheduler behavior.

The initial transport is a bounded local binary stream for diagnostics/replay. Do not put JSON serialization, filesystem I/O, socket I/O, or Rust FFI in the inference hot path. A later process transport can drain the queue on a separate thread. The Rust side receives bytes and validates them; the existing `unsafe_code = forbid` policy remains unchanged.

## 4. Version-1 event envelope

All integers are little-endian. The wire record is fixed-size and contains no pointers or variable-length payloads.

| Field | Width | Meaning |
|---|---:|---|
| `abi_version` | u16 | Must equal 1 |
| `record_size` | u16 | Exact v1 record size |
| `event_kind` | u16 | Closed event enum |
| `flags` | u16 | Must be zero unless defined by v1 |
| `arena_generation` | u64 | Monotonic generation assigned by executor |
| `event_sequence` | u64 | Monotonic per producer/generation |
| `request_key` | u64 | Opaque caller-assigned request/session correlation key |
| `slot` | u32 | Scheduler slot, or `u32::MAX` if not applicable |
| `slot_version` | u64 | Version copied from a work row; zero when no work-row version is available |
| `position` | u32 | Absolute token position, or zero if not applicable |
| `token_count` | u32 | Token count/length relevant to event |
| `result` | i64 | Scheduler return value/status |
| `free_pages` | u32 | Snapshot from `sb_free_blocks`, or `u32::MAX` if unavailable |
| `work_kind` | u16 | 0 = none, 1 = prefill, 2 = decode; required for planned/completed work |
| `reserved` | u16 | Must be zero |

The exact Rust representation must use explicit integer fields and byte-level decoding; do not transmute untrusted bytes into a Rust struct. Reject unknown versions, wrong sizes, nonzero reserved bits, invalid enum values, non-monotonic sequence numbers, and stale arena generations. Rejection is counted and treated as missing telemetry, never as a runtime error.

## 5. Event vocabulary

V1 records only facts available at executor call boundaries:

- `ArenaCreated`: successful `sb_create`; assigns a new generation; arena capacities are not part of this event envelope.
- `ArenaDestroyed`: emitted after `sb_destroy`; closes the generation.
- `RequestAdmitted`: `sb_admit` result with request key, slot and admitted prompt/decode bounds.
- `PrefixMatched`: `sb_match` result and requested token count; the result is the authoritative matched length.
- `PrefixPublished`: `sb_publish` result; the result is the authoritative retained length.
- `WorkPlanned`: one record per copied work row, including kind, position, count and version.
- `WorkCompleted`: `sb_complete` result correlated to the exact copied work row/version, including its prefill/decode kind.
- `SlotMutated`: successful extend/truncate/clone with resulting length read via `sb_length`; `slot_version` remains zero because v1 has no public version getter outside work rows.
- `SlotReleased`: `sb_release` result and pre-release request/slot correlation.
- `CacheEvictionObserved`: `sb_evict` result (pages reclaimed), not an invented victim identity.
- `ArenaCapacityObserved`: sampled `sb_free_blocks` value.

Speculative verifier calls may be recorded as opaque operation/result metadata in v1, but must not publish draft token IDs, probability vectors, random words, KV bytes, or pointers. Detailed speculative lifecycle semantics require a separately reviewed event extension.

## 6. SGF projection rules

- A request key is correlation metadata, not a globally unique identity. Scope it by arena generation and tenant namespace.
- Work rows with the same slot but different versions are distinct lifetimes. A completion is associated only with its exact planned version.
- Any mutation, release, cancellation, or arena-generation change invalidates prior slot-scoped observer handles.
- Prefix match/publish lengths are authoritative only for that call and exact token input; they do not prove KV compatibility outside the arena.
- Free-page counts are snapshots, not reservations or guarantees.
- V1 cannot claim exact physical page identity, pin counts, duplicate physical replicas, radix-edge ownership, or the exact evicted logical prefix. CoRE physical-replica accounting and APP eviction eligibility therefore remain disabled for these records.
- APP may replay request/prompt rewrite and completed-work history as a shadow policy, but cannot propose a native eviction until a future ABI exposes a stable candidate identity and an engine-confirmed eligibility check.
- Missing, dropped, malformed, or out-of-order telemetry degrades to unknown/miss. Never reconstruct ownership optimistically.

## 7. Required tests before native instrumentation

1. Encode/decode golden v1 records and reject every invalid header/reserved/enum case.
2. Sequence monotonicity, wraparound policy, duplicate records and stale generation rejection.
3. Queue-full behavior proves producer remains non-blocking and increments dropped count.
4. Planned work and completion correlate only when slot and version both match.
5. Slot reuse, truncate, cancellation and arena recreation invalidate old handles.
6. Prefix match/publish report exact native return values, including partial-page prefixes.
7. No record contains a pointer, KV payload, token payload, probability vector or allocator operation.
8. Observer disabled/enabled runs produce identical scheduler call sequence and native outputs.
9. Unknown event versions are safely ignored by the SGF consumer.
10. Property/fuzz tests cover arbitrary byte streams and truncated records.

## 8. Staged implementation

- **O0 — this contract:** event envelope, facts, omissions and safety boundary reviewed.
- **O1 — offline Rust codec/replayer:** pure safe Rust; synthetic fixtures only; no native dependency.
- **O2 — executor-side NASM/C-free record producer:** only after PR #14 lands; bounded buffer, no syscalls or allocation in scheduler code.
- **O3 — asynchronous drain and SGF shadow projection:** opt-in, lossy telemetry semantics, no control feedback.
- **O4 — capability extension:** only after upstream ABI explicitly exposes stable page/candidate identity, pin/eligibility facts and atomic confirmation. This is a separate review and is not implied by O0–O3.

No performance, cache-hit, physical-reclamation, TTFT, or model-equivalence claim follows from this observer contract.
