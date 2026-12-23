#!/usr/bin/env python3
"""Evaluate deterministic retrieval baselines over Phase 1 JSONL fixtures."""
from __future__ import annotations

import argparse
import hashlib
import json
import re
import statistics
import subprocess
import tempfile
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



def native_rank_session(binary: str, queries: list[dict], session_rows: list[dict], top_k: int) -> dict[str, list[str]]:
    """Run the actual Rust ranker once for one isolated session."""
    ordered_ids = sorted(row["record_id"] for row in session_rows)
    numeric_ids = {record_id: index + 1 for index, record_id in enumerate(ordered_ids)}
    with tempfile.TemporaryDirectory(prefix="sgf-phase1-native-") as directory:
        root = Path(directory)
        records_path = root / "records.tsv"
        queries_path = root / "queries.tsv"
        records_path.write_text(
            "".join(
                f"{numeric_ids[row['record_id']]}\t{row['record_id']}\t{row['text']}\n"
                for row in session_rows
            ),
            encoding="utf-8",
        )
        queries_path.write_text(
            "".join(f"{row['query_id']}\t{row['query_text']}\n" for row in queries),
            encoding="utf-8",
        )
        completed = subprocess.run(
            [binary, str(records_path), str(queries_path), str(top_k)],
            check=True,
            capture_output=True,
            text=True,
        )
    ranked: dict[str, list[str]] = {}
    for line in completed.stdout.splitlines():
        query_id, separator, ids = line.partition("\t")
        if not separator:
            raise ValueError("native ranker emitted a malformed output line")
        ranked[query_id] = [item for item in ids.split(",") if item]
    if set(ranked) != {row["query_id"] for row in queries}:
        raise ValueError("native ranker omitted or duplicated query output")
    known_ids = set(numeric_ids)
    if any(record_id not in known_ids for ids in ranked.values() for record_id in ids):
        raise ValueError("native ranker returned an unknown record ID")
    return ranked


def normalize_answer(value: str) -> str:
    """Normalize answer text conservatively for exact-match scoring."""
    return " ".join(re.findall(r"\w+", value.casefold()))


def evaluate_query(query: dict, retrieved: list[dict], top_k: int, retrieval_policy: bool = True) -> dict:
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
    first_relevant_rank = next(
        (rank for rank, row in enumerate(retrieved[:top_k], start=1)
         if any(fact["fact_id"] in expected for fact in row["facts"])),
        None,
    )
    reciprocal_rank = 1.0 / first_relevant_rank if first_relevant_rank else 0.0
    answer_supported = (
        all(answer in retrieved_answers for answer in query["expected_answers"])
        if query["answerable"]
        else None
    )
    false_positive = (
        not query["answerable"] and any(row["facts"] for row in retrieved[:top_k])
        if retrieval_policy
        else None
    )
    if not query["answerable"] and false_positive is not None:
        answer_supported = not false_positive
    expected_answers = {normalize_answer(answer) for answer in query["expected_answers"]}
    observed_answers = {normalize_answer(answer) for answer in retrieved_answers}
    exact_match = (
        bool(expected_answers) and expected_answers.issubset(observed_answers)
        if query["answerable"]
        else not any(row["facts"] for row in retrieved[:top_k])
    )
    true_positive = len(set(hits))
    false_negative = len(expected - set(hits))
    false_retrieved = len(set(ranked_fact_ids) - expected)
    denominator = 2 * true_positive + false_retrieved + false_negative
    fact_f1 = (2 * true_positive / denominator) if denominator else (1.0 if not expected else 0.0)
    provenance_coverage = len(set(hits)) / len(expected) if expected else None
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
        "answer_supported": answer_supported,
        "exact_match": exact_match,
        "fact_f1": fact_f1,
        "provenance_coverage": provenance_coverage,
        "false_positive": false_positive,
        "abstained": not retrieved if retrieval_policy else None,
    }


def summarize(rows: list[dict]) -> dict:
    if not rows:
        return {"queries": 0}
    answerable = [row for row in rows if row["answerable"]]
    unanswerable = [row for row in rows if not row["answerable"]]
    def mean(items: list[dict], key: str) -> float | None:
        values = [row[key] for row in items if row[key] is not None]
        return statistics.fmean(values) if values else None
    return {
        "queries": len(rows),
        "answerable_queries": len(answerable),
        "unanswerable_queries": len(unanswerable),
        "recall": mean(answerable, "recall"),
        "precision": mean(answerable, "precision"),
        "mrr": mean(answerable, "reciprocal_rank"),
        "supported_answer_rate": mean(answerable, "answer_supported"),
        "exact_match": mean(answerable, "exact_match"),
        "fact_f1": mean(answerable, "fact_f1"),
        "provenance_coverage": mean(answerable, "provenance_coverage"),
        "unanswerable_exact_abstention_rate": mean(unanswerable, "exact_match"),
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
    parser.add_argument("--native-ranker", help="path to the compiled phase1-rank executable")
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
    arms = ["full_context", "sliding_window", "rag_lexical", "sgf_rs_current_lexical"]
    if args.native_ranker:
        arms.append("sgf_rs_native_lexical")
    args.out.mkdir(parents=True, exist_ok=True)
    summary = {
        "schema_version": 1,
        "partition": args.partition,
        "seed": args.seed,
        "holdout_fraction": args.holdout_fraction,
        "top_k": args.top_k,
        "window_records": args.window_records,
        "adapter_status": "native Rust arm runs only when --native-ranker is supplied; Python parity arm remains available",
        "arms": {},
    }
    for arm in arms:
        results = []
        started = time.perf_counter()
        native_rankings = {}
        if arm == "sgf_rs_native_lexical":
            queries_by_session: dict[str, list[dict]] = defaultdict(list)
            for query in selected:
                queries_by_session[query["session_id"]].append(query)
            for session_id, session_queries in queries_by_session.items():
                native_rankings.update(
                    native_rank_session(args.native_ranker, session_queries, by_session.get(session_id, []), args.top_k)
                )
        for query in selected:
            session_rows = by_session.get(query["session_id"], [])
            if arm == "sgf_rs_native_lexical":
                by_id = {row["record_id"]: row for row in session_rows}
                retrieved = [by_id[record_id] for record_id in native_rankings[query["query_id"]]]
            else:
                retrieved = retrieve(arm, query, session_rows, args.top_k, args.window_records)
            evaluation_limit = (
                len(retrieved) if arm == "full_context"
                else args.window_records if arm == "sliding_window"
                else args.top_k
            )
            results.append(
                evaluate_query(
                    query,
                    retrieved,
                    evaluation_limit,
                    retrieval_policy=arm != "full_context",
                )
            )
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
