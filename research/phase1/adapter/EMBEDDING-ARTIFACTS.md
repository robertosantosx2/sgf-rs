# Phase 1 embedding artifacts

The vector-field evaluation consumes precomputed embeddings. This repository does not bundle an embedding model or claim to produce semantic vectors itself.

## Record embedding JSONL

Each line follows `schemas/embedding-record.schema.json` and contains:
- source `record_id` and `session_id`;
- `embedding_model` and immutable `embedding_revision`;
- `dimension`, `normalized`, and the numeric `vector`.

## Query embedding JSONL

Each line follows `schemas/embedding-query.schema.json` and carries the same model/revision/dimension/normalization metadata plus the query identity and vector.

Record and query vectors MUST use the same model revision, pooling, preprocessing, normalization, truncation, and dimension. A mismatch invalidates the run.

## Reproducibility

Store the provider name, model repository and immutable revision, tokenizer revision, pooling configuration, maximum input length, normalization flag, generation software version, and SHA-256 for both embedding files in the run manifest. Keep raw text and embeddings linked by stable record/query IDs.

The evaluation compares exact dot-product top-k against the SGF vector field using those same vectors. It measures the field's bounded-centroid approximation, not the intrinsic quality of the embedding model. Report embedding quality and SGF approximation separately.
