#!/usr/bin/env python3
"""Compare exact embedding retrieval with the native SGF vector field."""
from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
import tempfile
from collections import defaultdict
from pathlib import Path

from evaluate import evaluate_query, load_jsonl, session_partition, summarize


def metadata(row: dict) -> tuple[str, str, int, bool]:
    vector = row["vector"]
    dimension = row["dimension"]
    if len(vector) != dimension or not vector:
        raise ValueError(f"embedding dimension mismatch for {row.get('record_id', row.get('query_id'))}")
    if any(not isinstance(value, (int, float)) or not (-3.4028235e38 <= value <= 3.4028235e38) for value in vector):
        raise ValueError("embedding contains a value outside finite f32 range")
    return row["embedding_model"], row["embedding_revision"], dimension, row["normalized"]


def validate_embeddings(records: list[dict], queries: list[dict]) -> tuple[str, str, int, bool]:
    if not records or not queries:
        raise ValueError("record and query embedding sets must both be non-empty")
    expected = metadata(records[0])
    for row in records + queries:
        if metadata(row) != expected:
            raise ValueError("embedding model, revision, dimension, or normalization mismatch")
    if len({row["record_id"] for row in records}) != len(records):
        raise ValueError("duplicate record embedding ID")
    if len({row["query_id"] for row in queries}) != len(queries):
        raise ValueError("duplicate query embedding ID")
    return expected


def dot(left: list[float], right: list[float]) -> float:
    return sum(float(a) * float(b) for a, b in zip(left, right, strict=True))


def exact_rank(query_vector: list[float], session_embeddings: list[dict], limit: int) -> list[str]:
    ranked = [
        (dot(query_vector, row["vector"]), row["record_id"])
        for row in session_embeddings
    ]
    ranked.sort(key=lambda item: (-item[0], item[1]))
    return [record_id for _, record_id in ranked[:limit]]


def native_rank(
    binary: str,
    session_records: list[dict],
    session_queries: list[dict],
    embeddings_by_record: dict[str, dict],
    embeddings_by_query: dict[str, dict],
    field_slots: int,
    top_k: int,
) -> dict[str, list[str]]:
    ordered_ids = sorted(row["record_id"] for row in session_records)
    numeric_ids = {record_id: index + 1 for index, record_id in enumerate(ordered_ids)}
    reverse_ids = {value: key for key, value in numeric_ids.items()}
    with tempfile.TemporaryDirectory(prefix="sgf-phase1-vector-") as directory:
        root = Path(directory)
        records_path = root / "records.tsv"
        queries_path = root / "queries.tsv"
        record_lines = []
        for row in session_records:
            embedding = embeddings_by_record[row["record_id"]]
            vector = ",".join(format(value, ".9g") for value in embedding["vector"])
            record_lines.append(f"{numeric_ids[row['record_id']]}\t{row['sequence']}\t{vector}\n")
        records_path.write_text("".join(record_lines), encoding="utf-8")
        query_lines = []
        for query in session_queries:
            vector = ",".join(format(value, ".9g") for value in embeddings_by_query[query["query_id"]]["vector"])
            query_lines.append(f"{query['query_id']}\t{vector}\n")
        queries_path.write_text("".join(query_lines), encoding="utf-8")
        completed = subprocess.run(
            [binary, str(records_path), str(queries_path), str(field_slots), str(top_k)],
            check=True,
            capture_output=True,
            text=True,
        )
    ranked: dict[str, list[str]] = {}
    for line in completed.stdout.splitlines():
        query_id, separator, raw_ids = line.partition("\t")
        if not separator:
            raise ValueError("native vector ranker emitted malformed output")
        ranked[query_id] = [
            reverse_ids[int(value)] for value in raw_ids.split(",") if value
        ]
    if set(ranked) != {row["query_id"] for row in session_queries}:
        raise ValueError("native vector ranker omitted or duplicated query output")
    return ranked


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--records", type=Path, required=True)
    parser.add_argument("--queries", type=Path, required=True)
    parser.add_argument("--record-embeddings", type=Path, required=True)
    parser.add_argument("--query-embeddings", type=Path, required=True)
    parser.add_argument("--vector-ranker", required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--partition", choices=("all", "development", "heldout"), default="heldout")
    parser.add_argument("--seed", type=int, default=261222)
    parser.add_argument("--holdout-fraction", type=float, default=0.2)
    parser.add_argument("--top-k", type=int, default=5)
    parser.add_argument("--field-slots", type=int, default=128)
    args = parser.parse_args()
    if args.top_k < 1 or args.field_slots < 1:
        parser.error("top-k and field-slots must be positive")

    records = load_jsonl(args.records)
    queries = load_jsonl(args.queries)
    record_embeddings = load_jsonl(args.record_embeddings)
    query_embeddings = load_jsonl(args.query_embeddings)
    model, revision, dimension, normalized = validate_embeddings(record_embeddings, query_embeddings)
    records_by_session: dict[str, list[dict]] = defaultdict(list)
    queries_by_session: dict[str, list[dict]] = defaultdict(list)
    for row in records:
        records_by_session[row["session_id"]].append(row)
    for row in queries:
        if args.partition == "all" or session_partition(row["session_id"], args.seed, args.holdout_fraction) == args.partition:
            queries_by_session[row["session_id"]].append(row)
    embeddings_by_record = {row["record_id"]: row for row in record_embeddings}
    embeddings_by_query = {row["query_id"]: row for row in query_embeddings}
    selected_queries = [query for group in queries_by_session.values() for query in group]
    for query in selected_queries:
        embedding = embeddings_by_query.get(query["query_id"])
        if embedding is None:
            raise ValueError(f"missing query embedding: {query['query_id']}")
        if embedding["session_id"] != query["session_id"]:
            raise ValueError(f"query embedding session mismatch: {query['query_id']}")
    for session_id, session_queries in queries_by_session.items():
        for record in records_by_session.get(session_id, []):
            embedding = embeddings_by_record.get(record["record_id"])
            if embedding is None:
                raise ValueError(f"missing record embedding: {record['record_id']}")
            if embedding["session_id"] != session_id:
                raise ValueError(f"record embedding session mismatch: {record['record_id']}")

    results = {"exact_embedding_topk": [], "sgf_rs_vector_field": []}
    for session_id, session_queries in sorted(queries_by_session.items()):
        session_records = records_by_session.get(session_id, [])
        session_embeddings = [embeddings_by_record[row["record_id"]] for row in session_records]
        native = native_rank(
            args.vector_ranker,
            session_records,
            session_queries,
            embeddings_by_record,
            embeddings_by_query,
            args.field_slots,
            args.top_k,
        )
        by_id = {row["record_id"]: row for row in session_records}
        for query in session_queries:
            exact_ids = exact_rank(embeddings_by_query[query["query_id"]]["vector"], session_embeddings, args.top_k)
            for arm, ids in (
                ("exact_embedding_topk", exact_ids),
                ("sgf_rs_vector_field", native[query["query_id"]]),
            ):
                retrieved = [by_id[record_id] for record_id in ids]
                results[arm].append(evaluate_query(query, retrieved, args.top_k))

    args.out.mkdir(parents=True, exist_ok=True)
    summary = {
        "schema_version": 1,
        "partition": args.partition,
        "seed": args.seed,
        "embedding_model": model,
        "embedding_revision": revision,
        "embedding_dimension": dimension,
        "normalized": normalized,
        "field_slots": args.field_slots,
        "estimated_merge_count": sum(
            max(0, len(records_by_session.get(session_id, [])) - args.field_slots)
            for session_id in queries_by_session
        ),
        "record_embedding_sha256": hashlib.sha256(args.record_embeddings.read_bytes()).hexdigest(),
        "query_embedding_sha256": hashlib.sha256(args.query_embeddings.read_bytes()).hexdigest(),
        "source_record_count": sum(len(records_by_session.get(session_id, [])) for session_id in queries_by_session),
        "query_count": len(selected_queries),
        "top_k": args.top_k,
        "arms": {arm: summarize(rows) for arm, rows in results.items()},
        "evidence_boundary": "SGF vector-field approximation against exact dot-product retrieval over the same externally supplied embeddings; not an embedding-model or LLM answer-quality benchmark",
    }
    for arm, rows in results.items():
        (args.out / f"{arm}.jsonl").write_text(
            "".join(json.dumps(row, sort_keys=True, separators=(",", ":")) + "\n" for row in rows),
            encoding="utf-8",
        )
    (args.out / "summary.json").write_text(json.dumps(summary, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print(json.dumps(summary, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
