#!/usr/bin/env python3
"""Evaluate deterministic retrieval baselines over Phase 1 JSONL fixtures."""
from __future__ import annotations

import argparse
import hashlib
import json
import statistics
import time
from collections import defaultdict
from pathlib import Path


def load_jsonl(path: Path) -> list[dict]:
    with path.open(encoding="utf-8") as handle:
        return [json.loads(line) for line in handle if line.strip()]


def lexical_score(query: str, text: str) -> int:
    terms = {term.lower() for term in query.split()}
    lowered = text.lower()
    return sum(term in lowered for term in terms)


def session_partition(session_id: str, seed: int, holdout_fraction: float) -> str:
    digest = hashlib.sha256(f"{seed}:{session_id}".encode()).digest()
    value = int.from_bytes(digest[:8], "big") / 2**64
    return "heldout" if value < holdout_fraction else "development"


def rank_lexical(query: str, rows: list[dict], limit: int) -> list[dict]:
    ranked = [(lexical_score(query, row["text"]), row["record_id"], row) for row in rows]
    ranked = [item for item in ranked if item[0] > 0]
    ranked.sort(key=lambda item: (-item[0], item[1]))
    return [item[2] for item in ranked[:limit]]


def retrieve(arm: str, query: dict, session_rows: list[dict], top_k: int, window_records: int) -> list[dict]:
    if arm == "full_context":
        return list(session_rows)
    if arm == "sliding_window":
        return sorted(session_rows, key=lambda row: row["sequence"])[-window_records:]
    if arm in {"rag_lexical", "sgf_rs_current_lexical"}:
        # sgf-recall::rank_records uses the same distinct, case-insensitive
        # substring-term score and record-ID tie-break. This is a parity model,
        # not execution of the Rust crate; see the adapter limitation in README.
        return rank_lexical(query["query_text"], session_rows, top_k)
    raise ValueError(f"unknown arm: {arm}")


def evaluate_query(query: dict, retrieved: list[dict], top_k: int) -> dict:
    expected = set(query["expected_fact_ids"])
    ranked_fact_ids = []
    retrieved_answers = []
    for row in retrieved[:top_k]:
        for fact in row["facts"]:
            ranked_fact_ids.append(fact["fact_id"])
            retrieved_answers.append(fact["answer"])
    hits = [fact_id for fact_id in ranked_fact_ids if fact_id in expected]
    recall = len(set(hits)) / len(expected) if expected else 1.0
    precision = len(set(hits)) / min(top_k, len(retrieved)) if expected and retrieved else (0.0 if expected else 1.0)
    reciprocal_rank = next((1.0 / (rank + 1) for rank, fact_id in enumerate(ranked_fact_ids) if fact_id in expected), 0.0)
    answer_supported = all(answer in retrieved_answers for answer in query["expected_answers"])
    false_positive = not query["answerable"] and any(row["facts"] for row in retrieved[:top_k])
    return {
        "query_id": query["query_id"],
        "session_id": query["session_id"],
        "distance_bucket": query["distance_bucket"],
        "answerable": query["answerable"],
        "expected_fact_ids": sorted(expected),
        "retrieved_record_ids": [row["record_id"] for row in retrieved[:top_k]],
        "retrieved_fact_ids": ranked_fact_ids,
        "recall": recall,
        "precision": precision,
        "reciprocal_rank": reciprocal_rank,
        "answer_supported": answer_supported if query["answerable"] else not false_positive,
        "false_positive": false_positive,
        "abstained": not retrieved,
    }


def summarize(rows: list[dict]) -> dict:
    if not rows:
        return {"queries": 0}
    answerable = [row for row in rows if row["answerable"]]
    unanswerable = [row for row in rows if not row["answerable"]]
    def mean(items: list[dict], key: str) -> float:
        return statistics.fmean(row[key] for row in items) if items else 0.0
    return {
        "queries": len(rows),
        "answerable_queries": len(answerable),
        "unanswerable_queries": len(unanswerable),
        "recall": mean(answerable, "recall"),
        "precision": mean(answerable, "precision"),
        "mrr": mean(answerable, "reciprocal_rank"),
        "supported_answer_rate": mean(answerable, "answer_supported"),
        "unanswerable_false_positive_rate": mean(unanswerable, "false_positive"),
        "abstention_rate": mean(unanswerable, "abstained"),
        "by_distance": {
            bucket: {
                "queries": len(group),
                "recall": mean([row for row in group if row["answerable"]], "recall"),
                "mrr": mean([row for row in group if row["answerable"]], "reciprocal_rank"),
            }
            for bucket in sorted({row["distance_bucket"] for row in rows})
            for group in [[row for row in rows if row["distance_bucket"] == bucket]]
        },
    }


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--records", type=Path, required=True)
    parser.add_argument("--queries", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--partition", choices=("all", "development", "heldout"), default="heldout")
    parser.add_argument("--seed", type=int, default=261222)
    parser.add_argument("--holdout-fraction", type=float, default=0.2)
    parser.add_argument("--top-k", type=int, default=5)
    parser.add_argument("--window-records", type=int, default=8)
    args = parser.parse_args()
    if not 0.0 < args.holdout_fraction < 1.0 or args.top_k < 1 or args.window_records < 1:
        parser.error("holdout fraction must be in (0,1), and budgets must be positive")
    records = load_jsonl(args.records)
    queries = load_jsonl(args.queries)
    by_session: dict[str, list[dict]] = defaultdict(list)
    for record in records:
        by_session[record["session_id"]].append(record)
    selected = [
        query for query in queries
        if args.partition == "all" or session_partition(query["session_id"], args.seed, args.holdout_fraction) == args.partition
    ]
    arms = ("full_context", "sliding_window", "rag_lexical", "sgf_rs_current_lexical")
    args.out.mkdir(parents=True, exist_ok=True)
    summary = {
        "schema_version": 1,
        "partition": args.partition,
        "seed": args.seed,
        "holdout_fraction": args.holdout_fraction,
        "top_k": args.top_k,
        "window_records": args.window_records,
        "adapter_status": "reference-compatible Python parity model; native Rust execution is NOT RUN",
        "arms": {},
    }
    for arm in arms:
        results = []
        started = time.perf_counter()
        for query in selected:
            session_rows = by_session.get(query["session_id"], [])
            retrieved = retrieve(arm, query, session_rows, args.top_k, args.window_records)
            results.append(evaluate_query(query, retrieved, args.top_k))
        elapsed = time.perf_counter() - started
        summary["arms"][arm] = {
            **summarize(results),
            "elapsed_seconds": elapsed,
            "latency_ms_per_query": elapsed * 1000 / len(results) if results else 0.0,
        }
        with (args.out / f"{arm}.jsonl").open("w", encoding="utf-8", newline="\n") as handle:
            for row in results:
                handle.write(json.dumps(row, sort_keys=True, separators=(",", ":")) + "\n")
    (args.out / "summary.json").write_text(json.dumps(summary, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print(json.dumps(summary, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
