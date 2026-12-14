# Orbital store reliability roadmap

**Status:** design and threat-model document; roadmap items are not implemented unless explicitly marked current.

## Current behavior

The v1 store is append-only, sequentially read, version-framed and protected by FNV-1a for accidental corruption detection. Reported write/sync failures trigger a best-effort truncate-and-sync rollback. Sudden process or power loss can leave a corrupt tail. There is no encryption, deletion, compaction, index, inter-process writer coordination or authenticated integrity.

## Data and trust boundaries

Treat the store and every frame as untrusted input. Validate all lengths and arithmetic before allocation, cap individual records and total work, reject unknown versions/fidelity values, and never deserialize opaque payload bytes as trusted structures. FNV-1a is not an authenticity mechanism. Sensitive payloads must not be stored in this experimental format.

## Proposed work, in dependency order

### S1 — deterministic scan and recovery report

Add a read-only scanner that reports the last fully validated byte offset, record count, first invalid offset and typed failure. It must not mutate or truncate the file. Test empty files, partial header, partial body, checksum mismatch, oversized length and valid-prefix-plus-corrupt-tail.

### S2 — explicit repair command

Only after S1 is stable, add an opt-in CLI repair operation requiring an explicit target and confirmation flag. Preserve the original file or write a repaired copy by default; never silently truncate on open. Record original length, retained length and validation evidence.

### S3 — index sidecar

Design a rebuildable sidecar keyed by record ID and session/range. The log remains authoritative. Bind the index to the exact log identity and committed length; discard/rebuild stale or corrupt indexes. Test duplicate IDs and crash points between log and index updates.

### S4 — concurrency contract

Choose either exclusive process lock or single-writer service semantics. Until implemented, document single-process/single-writer only. Add contention tests before advertising concurrent access.

### S5 — deletion and compaction

Define deletion semantics first: logical tombstone, key destruction (only if encrypted), or physical rewrite. Compaction must be atomic at the file-generation level, preserve record identity/provenance and verify the replacement before switching. Do not promise secure erasure on ordinary filesystems.

### S6 — cryptographic protection

Select authenticated encryption only after key-management requirements are specified. Separate confidentiality, authenticity and accidental-corruption checks. Never invent or embed a default key; make nonce uniqueness and key rotation explicit.

## Operational metrics

Measure scan/reopen time, bytes scanned, append latency p50/p95, lookup latency p50/p95, index rebuild cost, compaction peak disk usage and recovery behavior. Report file bytes separately from RSS/VRAM.

## Non-goals

This roadmap does not claim crash-safe transactions, secure deletion, encrypted storage, multi-writer safety or production durability today.