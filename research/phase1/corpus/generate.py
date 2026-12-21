#!/usr/bin/env python3
"""Generate a deterministic, synthetic long-context retrieval corpus."""
from __future__ import annotations

import argparse
import json
import random
from pathlib import Path

KINDS = ("identifier", "numeric", "entity", "temporal", "relational", "revision")
DISTANCES = ("near", "medium", "far")


def build(seed: int, conversations: int, facts_per_conversation: int) -> tuple[list[dict], list[dict]]:
    rng = random.Random(seed)
    records: list[dict] = []
    queries: list[dict] = []
    for session_no in range(conversations):
        session = f"session-{session_no:04d}"
        facts: list[tuple[dict, dict]] = []
        for fact_no in range(facts_per_conversation):
            kind = KINDS[(session_no + fact_no) % len(KINDS)]
            fact_id = f"{session}-fact-{fact_no:03d}"
            answer = {
                "identifier": f"SGF-{session_no:04d}-{fact_no:03d}",
                "numeric": str(1000 + session_no * 10 + fact_no),
                "entity": f"Entity-{session_no:04d}-{fact_no:03d}",
                "temporal": f"2026-11-{(fact_no % 28) + 1:02d}",
                "relational": f"relation-{session_no:04d}-{fact_no:03d}",
                "revision": f"revision-{session_no:04d}-{fact_no:03d}-current",
            }[kind]
            subject = f"topic{session_no} item{fact_no}"
            text = f"Recorded {kind} fact for {subject}: the verified value is {answer}."
            record = {
                "schema_version": 1,
                "record_id": f"{session}-record-{fact_no:03d}",
                "session_id": session,
                "sequence": 0,
                "text": text,
                "facts": [{"fact_id": fact_id, "answer": answer, "kind": kind, "status": "current"}],
            }
            query = {
                "schema_version": 1,
                "query_id": f"{session}-query-{fact_no:03d}",
                "session_id": session,
                "query_text": f"What is the verified {kind} value for {subject}?",
                "expected_fact_ids": [fact_id],
                "expected_answers": [answer],
                "answerable": True,
                "distance_bucket": rng.choice(DISTANCES),
            }
            facts.append((record, query))

        distractors = []
        for distractor_no in range(facts_per_conversation * 4):
            distractors.append({
                "schema_version": 1,
                "record_id": f"{session}-distractor-{distractor_no:03d}",
                "session_id": session,
                "sequence": 0,
                "text": (
                    f"Unrelated discussion {distractor_no}: general planning, status, "
                    f"notes, and background material for topic{session_no}."
                ),
                "facts": [],
            })
        timeline = [(record, query) for record, query in facts]
        rng.shuffle(timeline)
        stream: list[dict] = []
        for record, query in timeline:
            stream.append(record)
            query["distance_bucket"] = "near"
            query["_target_record_id"] = record["record_id"]
        stream.extend(distractors)
        rng.shuffle(stream)
        for sequence, record in enumerate(stream):
            record["sequence"] = sequence
        positions = {record["record_id"]: record["sequence"] for record in stream}
        for record, query in facts:
            target = query.pop("_target_record_id")
            gap = len(stream) - positions[target] - 1
            query["distance_bucket"] = "near" if gap < 4 else "medium" if gap < 12 else "far"
            queries.append(query)
        records.extend(stream)

        absent = {
            "schema_version": 1,
            "query_id": f"{session}-query-absent",
            "session_id": session,
            "query_text": f"What is the verified absent-value for topic{session_no}?",
            "expected_fact_ids": [],
            "expected_answers": [],
            "answerable": False,
            "distance_bucket": "absent",
        }
        queries.append(absent)
    return records, queries


def write_jsonl(path: Path, rows: list[dict]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("w", encoding="utf-8", newline="\n") as handle:
        for row in rows:
            handle.write(json.dumps(row, sort_keys=True, separators=(",", ":")) + "\n")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--seed", type=int, default=261222)
    parser.add_argument("--conversations", type=int, default=200)
    parser.add_argument("--facts-per-conversation", type=int, default=5)
    args = parser.parse_args()
    if args.conversations < 1 or args.facts_per_conversation < 1:
        parser.error("conversation and fact counts must be positive")
    records, queries = build(args.seed, args.conversations, args.facts_per_conversation)
    write_jsonl(args.out / "records.jsonl", records)
    write_jsonl(args.out / "queries.jsonl", queries)
    manifest = {
        "schema_version": 1,
        "seed": args.seed,
        "conversations": args.conversations,
        "facts_per_conversation": args.facts_per_conversation,
        "record_count": len(records),
        "query_count": len(queries),
        "split_policy": "session-level; consumers must not split queries from one session across partitions",
        "generator": "research/phase1/corpus/generate.py",
    }
    (args.out / "manifest.json").write_text(json.dumps(manifest, indent=2, sort_keys=True) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
