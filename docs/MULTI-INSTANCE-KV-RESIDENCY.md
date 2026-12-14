# Multi-instance KV residency control plane

**Status:** architecture specification plus initial in-process exact-KV directory/transfer primitives. No distributed directory service, transfer backend or KV tensor adapter exists.

The initial Rust model is in `sgf-cache`: caller-supplied namespace/prefix digests, logical block IDs, multiple physical replicas, per-replica pins, last-copy protection, duplicate-HBM-only reclamation, and a source-pinned generation-fenced transfer commit. It is not thread-safe or distributed; the runtime must still provide canonical cryptographic hashing, leases/fencing, durable metadata, transfer I/O, verification and restart reconciliation.

## Goal

Apply CoRE's global-reachability principle to exact KV blocks across data-parallel instances and host storage, while retaining SGF's semantic field and orbital source store as separate subsystems. Optimize reachable contiguous-prefix reuse under a fixed aggregate capacity, not per-instance cache hit rate.

## Logical object and physical replicas

A LogicalKvBlock is an immutable identity plus compatibility namespace and prefix-chain position. It is not a tensor allocation. A directory entry maps it to zero or more physical replicas: InstanceHbm(instance_id, allocation_id, generation), SharedHost(object_id, generation), and optionally a future peer-accessible memory tier.

Track logical identity, physical locations, active pins, transfer state, and capacity accounting independently. Peer reads may intentionally create multiple HBM replicas. The directory must count them as duplicate physical capacity while exposing one logical reusable block.

### Compatibility namespace

A directory key must include a digest of a canonical, versioned compatibility manifest containing at least model weight/revision fingerprint, tokenizer and chat-template fingerprint, KV block size, KV dtype, tensor layout/strides, attention/KV-head map, TP/PP/DP rank semantics, RoPE/position configuration, multimodal content identity rules, and runtime/cache ABI version. Add tenant/security-domain namespace by default. Unknown manifest fields or mismatches mean cache miss, not best-effort reuse.

Within a namespace, use a cryptographic chained prefix digest over canonical token/media identity and previous block digest. A digest hit is only a candidate: validate metadata and, where required, content checksum before exposing bytes. Do not rely on process-random hash seeds or token-only identity for cross-process compatibility.

## Request lookup and reachable frontier

Given request blocks b[0..n), resolve in order: local HBM, peer HBM via global directory, shared host tier. Stop at the first missing/unreachable block. Only the leading contiguous run is reusable. Do not count later cached blocks as a prefix hit if an earlier block is absent. Coalesce adjacent peer/host blocks into bounded transfers. Record per-tier source, transfer time and recomputed tail.

## Residency state machine

- ActiveLocal: pinned by one or more live requests; never a victim.
- InactiveResident: valid, discoverable in one or more tiers.
- Demoting: source remains valid/pinned while destination write is in flight.
- Promoting: destination is being populated; source remains valid until verification.
- RetiringReplica: a redundant physical copy can be reclaimed after directory generation checks.
- Absent: no physical copy.

### CoRE operations

**Register:** publish only after block bytes and compatibility metadata are complete. Use generation/fencing tokens to prevent stale writers from resurrecting an evicted location.

**Peer read:** pin source, copy/transfer, verify destination, register destination replica, then unpin source. Keep both HBM replicas as one logical object; no remote deletion on the read fast path.

**HBM eviction:** if another valid replica exists, reclaim this duplicate first. If this is the last copy and the block is inactive, demote to host; wait for successful write and verification before releasing HBM allocation. If no host tier exists, evict only under the configured policy and remove directory location with compare-and-swap generation.

**Host load:** pin host object, load to HBM, verify namespace/header/content, register HBM destination, then drop host copy only after successful destination commit and generation check. On failure retain host copy.

**Active block:** cannot be demoted or evicted until all request pins and transfer references are released.

## Directory consistency and failure handling

A distributed implementation must specify one of: strongly consistent transactional directory, per-key leases with fencing generations, or a single-writer/sharded owner protocol. Eventual consistency alone is insufficient for last-copy deletion. Required invariants:

1. Never remove the last verified copy before the replacement is committed.
2. A stale completion cannot overwrite a newer generation.
3. Duplicate-first eviction preserves at least one reachable replica unless an explicit final eviction is selected.
4. An in-flight transfer pins its source and reserves destination capacity.
5. Directory failure degrades to safe miss/recompute, never unsafe tensor reuse.
6. Restart reconciliation scans physical inventories and rebuilds directory entries; unverified orphans are quarantined, not returned.

## Accounting

Expose distinct logical block count, physical replica count, duplicate bytes, active/pinned bytes, in-flight bytes, unique bytes by tier, directory bytes, and reachable prefix bytes. Effective utilization is unique resident blocks divided by aggregate tier capacity. Also report per-request reachable frontier and cost-weighted source distribution. Never describe deduplication as eliminating all copies: active and transfer-time duplicates are legitimate.

## Scheduling interaction

Session affinity remains an optional scheduler optimization, not a correctness requirement. Compare load balancing, affinity-only, CoRE-only and CoRE+affinity. Peer access should be selected only when expected transfer latency plus directory overhead is below recomputation cost and does not violate isolation/topology constraints.

## SGF separation

CoRE's directory contains exact KV blocks only. SGF's semantic field can later provide a separate approximate memory tier, but must advertise fidelity and cannot satisfy an exact-KV lookup. Orbital source records are not KV blocks and must not be silently promoted into this directory. Any future bridge must be an explicit, model-specific restore operation with the runtime contract's causal/RoPE validation.

## Implementation gates

1. Deterministic abstract simulator and property tests.
2. Concurrent state-machine tests with duplicate insertions, racing evictions and transfer failures.
3. Namespace mismatch and tenant-isolation tests.
4. Prefix-frontier tests with holes and mixed local/peer/host placement.
5. Fault injection for crash before/after destination commit, directory update and source release.
6. Only then a connector adapter; no production claim before multi-process and model-level validation.
