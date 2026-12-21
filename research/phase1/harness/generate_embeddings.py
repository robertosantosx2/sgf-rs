#!/usr/bin/env python3
"""Generate reproducible record/query embeddings with sentence-transformers."""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
from typing import Any


def write_jsonl(path: Path, rows: list[dict[str, Any]]) -> None:
    with path.open("w", encoding="utf-8", newline="\n") as handle:
        for row in rows:
            handle.write(json.dumps(row, sort_keys=True, separators=(",", ":")) + "\n")


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def generate(args: argparse.Namespace) -> dict[str, Any]:
    try:
        import sentence_transformers
        import torch
        from sentence_transformers import SentenceTransformer
    except ImportError as error:
        raise RuntimeError(
            "install the optional sentence-transformers dependency in the research environment"
        ) from error

    records = [json.loads(line) for line in args.records.read_text(encoding="utf-8").splitlines() if line]
    queries = [json.loads(line) for line in args.queries.read_text(encoding="utf-8").splitlines() if line]
    model = SentenceTransformer(args.model, revision=args.revision, device=args.device)
    document_texts = [args.document_prefix + row["text"] for row in records]
    query_texts = [args.query_prefix + row["query_text"] for row in queries]
    document_vectors = model.encode(
        document_texts,
        batch_size=args.batch_size,
        normalize_embeddings=True,
        convert_to_numpy=True,
        show_progress_bar=False,
    )
    query_vectors = model.encode(
        query_texts,
        batch_size=args.batch_size,
        normalize_embeddings=True,
        convert_to_numpy=True,
        show_progress_bar=False,
    )
    if document_vectors.shape[1] != query_vectors.shape[1]:
        raise ValueError("record and query embedding dimensions differ")
    dimension = int(document_vectors.shape[1])
    record_rows = [
        {
            "schema_version": 1,
            "record_id": source["record_id"],
            "session_id": source["session_id"],
            "embedding_model": args.model,
            "embedding_revision": args.revision,
            "dimension": dimension,
            "normalized": True,
            "vector": [float(value) for value in vector],
        }
        for source, vector in zip(records, document_vectors, strict=True)
    ]
    query_rows = [
        {
            "schema_version": 1,
            "query_id": source["query_id"],
            "session_id": source["session_id"],
            "embedding_model": args.model,
            "embedding_revision": args.revision,
            "dimension": dimension,
            "normalized": True,
            "vector": [float(value) for value in vector],
        }
        for source, vector in zip(queries, query_vectors, strict=True)
    ]
    args.out.mkdir(parents=True, exist_ok=True)
    record_path = args.out / "record-embeddings.jsonl"
    query_path = args.out / "query-embeddings.jsonl"
    write_jsonl(record_path, record_rows)
    write_jsonl(query_path, query_rows)
    manifest = {
        "schema_version": 1,
        "embedding_model": args.model,
        "embedding_revision": args.revision,
        "sentence_transformers_version": sentence_transformers.__version__,
        "torch_version": torch.__version__,
        "dimension": dimension,
        "normalized": True,
        "device": args.device,
        "batch_size": args.batch_size,
        "document_prefix": args.document_prefix,
        "query_prefix": args.query_prefix,
        "record_count": len(record_rows),
        "query_count": len(query_rows),
        "record_embeddings_sha256": sha256(record_path),
        "query_embeddings_sha256": sha256(query_path),
    }
    (args.out / "embedding-manifest.json").write_text(
        json.dumps(manifest, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    return manifest


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--records", type=Path, required=True)
    parser.add_argument("--queries", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--model", required=True)
    parser.add_argument("--revision", required=True, help="immutable model commit SHA, not a moving branch or tag")
    parser.add_argument("--device", default="cpu")
    parser.add_argument("--batch-size", type=int, default=32)
    parser.add_argument("--document-prefix", default="")
    parser.add_argument("--query-prefix", default="")
    args = parser.parse_args()
    if args.batch_size < 1:
        parser.error("batch-size must be positive")
    print(json.dumps(generate(args), indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
