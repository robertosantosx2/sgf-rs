#!/usr/bin/env python3
"""Exercise the native vector adapter with tiny deterministic, non-semantic fixtures."""
from __future__ import annotations

import argparse
import json
import subprocess
import sys
from pathlib import Path


def write_jsonl(path: Path, rows: list[dict]) -> None:
    path.write_text(
        "".join(json.dumps(row, sort_keys=True, separators=(",", ":")) + "\n" for row in rows),
        encoding="utf-8",
    )


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--vector-ranker", required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    records = [
        {"schema_version": 1, "record_id": "r-alpha", "session_id": "smoke", "sequence": 0,
         "text": "alpha record", "facts": [{"fact_id": "f-alpha", "answer": "A", "kind": "entity", "status": "current"}]},
        {"schema_version": 1, "record_id": "r-beta", "session_id": "smoke", "sequence": 1,
         "text": "beta record", "facts": [{"fact_id": "f-beta", "answer": "B", "kind": "entity", "status": "current"}]},
    ]
    queries = [
        {"schema_version": 1, "query_id": "q-alpha", "session_id": "smoke", "query_text": "alpha",
         "expected_fact_ids": ["f-alpha"], "expected_answers": ["A"], "answerable": True, "distance_bucket": "near"},
        {"schema_version": 1, "query_id": "q-beta", "session_id": "smoke", "query_text": "beta",
         "expected_fact_ids": ["f-beta"], "expected_answers": ["B"], "answerable": True, "distance_bucket": "near"},
    ]
    common = {
        "schema_version": 1, "session_id": "smoke", "embedding_model": "synthetic-smoke",
        "embedding_revision": "fixture-v1", "dimension": 2, "normalized": True,
    }
    record_embeddings = [
        {**common, "record_id": "r-alpha", "vector": [1.0, 0.0]},
        {**common, "record_id": "r-beta", "vector": [0.0, 1.0]},
    ]
    query_embeddings = [
        {**common, "query_id": "q-alpha", "vector": [1.0, 0.0]},
        {**common, "query_id": "q-beta", "vector": [0.0, 1.0]},
    ]
    paths = {
        "records": args.out / "records.jsonl",
        "queries": args.out / "queries.jsonl",
        "record_embeddings": args.out / "record-embeddings.jsonl",
        "query_embeddings": args.out / "query-embeddings.jsonl",
    }
    for key, rows in (
        ("records", records),
        ("queries", queries),
        ("record_embeddings", record_embeddings),
        ("query_embeddings", query_embeddings),
    ):
        write_jsonl(paths[key], rows)
    subprocess.run(
        [
            sys.executable,
            str(Path(__file__).with_name("vector_evaluate.py")),
            "--records", str(paths["records"]),
            "--queries", str(paths["queries"]),
            "--record-embeddings", str(paths["record_embeddings"]),
            "--query-embeddings", str(paths["query_embeddings"]),
            "--vector-ranker", args.vector_ranker,
            "--out", str(args.out / "results"),
            "--partition", "all",
            "--field-slots", "2",
            "--top-k", "1",
        ],
        check=True,
    )


if __name__ == "__main__":
    main()
