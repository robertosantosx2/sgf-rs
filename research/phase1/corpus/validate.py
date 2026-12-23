#!/usr/bin/env python3
"""Validate Phase 1 JSONL schemas, referential integrity, splits and hashes."""
from __future__ import annotations

import argparse
import hashlib
import json
from collections import Counter, defaultdict
from pathlib import Path

from jsonschema import Draft202012Validator


ROOT = Path(__file__).resolve().parents[1]
SCHEMAS = ROOT / "schemas"


def load_jsonl(path: Path) -> list[dict]:
    rows = []
    with path.open(encoding="utf-8") as handle:
        for line_number, line in enumerate(handle, start=1):
            if not line.strip():
                raise ValueError(f"{path}:{line_number}: blank JSONL line")
            try:
                value = json.loads(line)
            except json.JSONDecodeError as error:
                raise ValueError(f"{path}:{line_number}: invalid JSON: {error}") from error
            if not isinstance(value, dict):
                raise ValueError(f"{path}:{line_number}: each row must be an object")
            rows.append(value)
    return rows


def validate_schema(rows: list[dict], schema_path: Path, label: str) -> None:
    schema = json.loads(schema_path.read_text(encoding="utf-8"))
    validator = Draft202012Validator(schema)
    errors = []
    for index, row in enumerate(rows, start=1):
        for error in validator.iter_errors(row):
            location = ".".join(str(part) for part in error.absolute_path) or "<root>"
            errors.append(f"{label}[{index}] {location}: {error.message}")
    if errors:
        raise ValueError("\n".join(errors[:50]))


def session_partition(session_id: str, seed: int, holdout_fraction: float) -> str:
    digest = hashlib.sha256(f"{seed}:{session_id}".encode("utf-8")).digest()
    fraction = int.from_bytes(digest[:8], "big") / 2**64
    return "heldout" if fraction < holdout_fraction else "development"


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def validate_corpus(records_path: Path, queries_path: Path, seed: int, holdout_fraction: float) -> dict:
    if not 0.0 < holdout_fraction < 1.0:
        raise ValueError("holdout fraction must be strictly between zero and one")
    records = load_jsonl(records_path)
    queries = load_jsonl(queries_path)
    validate_schema(records, SCHEMAS / "record.schema.json", "records")
    validate_schema(queries, SCHEMAS / "query.schema.json", "queries")

    record_ids = set()
    fact_ids_by_session: dict[str, set[str]] = defaultdict(set)
    record_sessions = set()
    for row in records:
        record_id = row["record_id"]
        if record_id in record_ids:
            raise ValueError(f"duplicate record_id: {record_id}")
        record_ids.add(record_id)
        record_sessions.add(row["session_id"])
        for fact in row["facts"]:
            fact_id = fact["fact_id"]
            if fact_id in fact_ids_by_session[row["session_id"]]:
                raise ValueError(f"duplicate fact_id in session {row['session_id']}: {fact_id}")
            fact_ids_by_session[row["session_id"]].add(fact_id)

    query_ids = set()
    query_sessions = set()
    for query in queries:
        query_id = query["query_id"]
        if query_id in query_ids:
            raise ValueError(f"duplicate query_id: {query_id}")
        query_ids.add(query_id)
        session_id = query["session_id"]
        query_sessions.add(session_id)
        expected = set(query["expected_fact_ids"])
        if query["answerable"] != bool(expected):
            raise ValueError(f"answerability/fact mismatch: {query_id}")
        if len(query["expected_answers"]) != len(query["expected_fact_ids"]):
            raise ValueError(f"answer/fact cardinality mismatch: {query_id}")
        unknown = expected - fact_ids_by_session.get(session_id, set())
        if unknown:
            raise ValueError(f"{query_id} references missing session facts: {sorted(unknown)}")
        if not expected and query["distance_bucket"] != "absent":
            raise ValueError(f"unanswerable query must use absent bucket: {query_id}")

    if record_sessions != query_sessions:
        raise ValueError("record and query session sets differ")
    partitions = {
        session_id: session_partition(session_id, seed, holdout_fraction)
        for session_id in sorted(query_sessions)
    }
    development = {session for session, part in partitions.items() if part == "development"}
    heldout = {session for session, part in partitions.items() if part == "heldout"}
    if development & heldout or development | heldout != query_sessions:
        raise ValueError("conversation-level split is not disjoint and exhaustive")
    if not development or not heldout:
        raise ValueError("split must contain at least one conversation in each partition")

    return {
        "schema_version": 1,
        "seed": seed,
        "holdout_fraction": holdout_fraction,
        "record_count": len(records),
        "query_count": len(queries),
        "conversation_count": len(query_sessions),
        "answerable_query_count": sum(query["answerable"] for query in queries),
        "unanswerable_query_count": sum(not query["answerable"] for query in queries),
        "development_conversation_count": len(development),
        "heldout_conversation_count": len(heldout),
        "development_session_ids": sorted(development),
        "heldout_session_ids": sorted(heldout),
        "input_sha256": {
            "records.jsonl": sha256_file(records_path),
            "queries.jsonl": sha256_file(queries_path),
            "record.schema.json": sha256_file(SCHEMAS / "record.schema.json"),
            "query.schema.json": sha256_file(SCHEMAS / "query.schema.json"),
        },
    }


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--records", type=Path, required=True)
    parser.add_argument("--queries", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--seed", type=int, default=261222)
    parser.add_argument("--holdout-fraction", type=float, default=0.2)
    args = parser.parse_args()
    report = validate_corpus(args.records, args.queries, args.seed, args.holdout_fraction)
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(report, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print(json.dumps({key: value for key, value in report.items() if not key.endswith("_ids")}, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
