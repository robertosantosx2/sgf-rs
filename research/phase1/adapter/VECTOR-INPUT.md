# SGF vector-field Phase 1 adapter

The `phase1-vector-rank` binary exercises the current `sgf-field::SemanticField` implementation with precomputed vectors supplied by an embedding provider.

## Input protocol

Records TSV:

`numeric_record_id<TAB>token_position<TAB>comma-separated-f32-vector`

Queries TSV:

`query_id<TAB>comma-separated-f32-vector`

The binary builds one field from the supplied record vectors, using the same vector as key and value, then ranks wells with the field's mass-corrected logit. It returns original record IDs through the provenance stored in each well. The caller must invoke it separately for each session to enforce session isolation.

## Run

```sh
cargo run --locked -p sgf-recall --bin phase1-vector-rank -- records.tsv queries.tsv 128 10
```

Arguments are record TSV, query TSV, field slot capacity, and maximum returned source records.

## Interpretation

This is a vector-field experiment, not an embedding model. The adapter does not generate embeddings. Its results are meaningful as semantic-retrieval evidence only when record and query vectors come from the same pinned, documented embedding model and preprocessing pipeline.

Compare its results with exact dot-product top-k over the same vectors. That baseline isolates the approximation introduced by fixed-capacity well merging. It does not measure language-model answer quality. Preserve model identifier/revision, tokenizer/preprocessing, dimensions, normalization, pooling, truncation, and checksums with every embedding artifact.

The field's mass correction and centroid merge are engineering hypotheses. Report slot budget, merge count, source provenance recall, exact-vector baseline recall, and per-query errors. Do not treat well similarity as proof of exact KV compatibility.
