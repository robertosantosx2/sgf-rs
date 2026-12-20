# SGF integration checkpoint — 2026-12-20

## Purpose

Record the verified cross-repository integration boundary for SGF-RS, Strata,
TensorFold and llm.asm. This is a source/CI checkpoint, not a claim of live
runtime integration across the four projects.

## SGF-RS

- Main checkpoint: `9aca2b6f7ee99742a5fe5db7355a4f7451532f64`.
- PRs #158 and #159 add observation of pending image-copy and live-checkpoint
  copy lifetimes to the Strata adapter model.
- Pending-copy flags are stage-local. A pending copy in any stage blocks the
  whole checkpoint group from becoming an APP candidate.
- Post-merge main CI passed: [run #50680900658](https://github.com/robertosantosx2/sgf-rs/actions/runs/50680900658).
- The adapter remains a metadata/observation model. It does not own Strata's
  cache, expose native buffers, reclaim pages, or publish a live producer.
- No model K/V extraction, RoPE/frame adapter, GQA/MQA/hybrid integration,
  exact causal KV restoration, GPU kernels, or real-model quality/throughput
  evidence is claimed.

## Strata

- Upstream baseline used by the current fork integration branch:
  `498e83443241ed51e7054ce5c89dcd90406aa10f`.
- Documentation PRs #36 (read-only observer RFC) and #37 (owner-boundary
  audit) are merged into `integration/upstream-main-20261220`, whose head is
  `654fc4113a46a9c7b0787b9b15a9466441011a0a`.
- The audit identifies `ConversationCache` as stack-owned in the generation
  scope. Safe observation therefore requires a synchronous owner-thread call
  returning copied DTO values; no cache pointers, buffer references, Vulkan
  handles or ownership tokens may escape.
- Per-instance serials are not durable session identity. A stable generation
  source and the owner-thread/facade decision still require maintainer
  agreement.
- PR #35 combines the current-main ColdStore, Oracle, WYN host-contract and
  staged-DMA error-path work. It remains draft. Its own description explicitly
  records that CPU/CUDA builds, CTest, DMA fault injection, Oracle runtime
  capture, WYN runtime evaluation and GPU validation have not run.
- PRs #30, #31, #33 and #34 also remain open. They are not merge-ready based
  on source review alone. WYN is contract-only; Oracle is opt-in; DMA remains
  staged-copy; ColdStore applies only to native physical offsets.
- No native Strata build, CUDA runtime, inference, or hardware validation is
  claimed in this checkpoint.

## llm.asm

- Main head at checkpoint: `694721777f720a6e858021a143720bd5997f0be8`.
- PR #20, bounded page-major KV span resolution, merged as
  `90928a052b82bd27a5b08a2435e1b6d6f1008ae4`.
- PR #40 closed the serial executor integration documentation checkpoint.
  It records the scheduler prepare/publish path and one-token paged executor
  adapter as integrated, including Qwen3-0.6B prefill parity
  (`max_abs=0`, `max_rel=0`), paged decode, chat reset, native tests and
  GRUB/QEMU boot in [CI run #50257564272](https://github.com/robertosantosx2/llm.asm/actions/runs/50257564272).
- Main CI after PR #40 passed:
  [run #50258441848](https://github.com/robertosantosx2/llm.asm/actions/runs/50258441848).
- Remaining limitations recorded by PR #40: MSI hardware validation,
  multi-turn end-to-end chat continuation, multi-slot batching, SGF producer,
  and parallel workers.
- The scheduler span resolver still does not by itself constitute a complete
  SGF producer or a live bridge to SGF-RS.

## TensorFold

- Upstream roadmap issue: [#2444](https://github.com/ashhart/TensorFold/issues/2444).
- Our observer coordination request is recorded in the issue discussion:
  [comment](https://github.com/ashhart/TensorFold/issues/2444#issuecomment-7745043081).
- The latest owner comments discuss roadmap work, but do not answer whether
  the proposed SGF read-only observer should be a follow-up phase or a
  separately tracked issue.
- No TensorFold implementation, issue claim, or upstream PR is started.
- Existing Vulkan pool lifetime constraints remain decisive: slot reuse,
  generation/ABA protection, references, sparse binding, DMA and timeline
  completion must be observed from TensorFold's own ownership boundary.
  An SGF-side allocator or raw-handle observer would be unsafe and duplicative.

## Shared next gates

1. Keep the SGF-RS adapter descriptive and fail-closed; do not infer reclaim
   permission from pending-copy completion or a metadata snapshot.
2. Obtain Strata maintainer agreement on owner-thread observation, durable
   generation identity and whether an uncorrelated one-shot snapshot is useful.
3. Run Strata CPU configuration/build/CTest on the exact combined checkpoint;
   then validate CUDA compilation and targeted DMA/Oracle tests before
   promoting any runtime claims.
4. Continue llm.asm from its merged serial paged executor. The next code change
   must be sequential and preserve contiguous fallback, scheduler/KV version
   fences, COW and exact numerical parity. Do not start a parallel executor
   rewrite.
5. Wait for TensorFold maintainer direction before changing its API or source.
6. Keep hardware, inference quality, throughput and MSI claims separate from
   GitHub Actions source/CI evidence.

## Status vocabulary

- **Source-reviewed:** code or ownership boundaries inspected.
- **CI-passed:** the cited GitHub Actions workflow passed.
- **Hardware/runtime-validated:** only when the exact hardware/runtime test was
  actually executed and its evidence is recorded.

This checkpoint currently contains source-reviewed and CI-passed evidence in
specific repositories. It does not claim end-to-end SGF integration.
