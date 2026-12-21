# Native SGF-RS Phase 1 adapter

The `phase1-rank` binary invokes the canonical Rust `sgf_recall::rank_records` function over a batch of records and queries.

## TSV protocol

Records: `numeric_id<TAB>external_record_id<TAB>UTF-8 source text`, one record per line.

Queries: `query_id<TAB>query text`, one query per line.

The numeric IDs must be unique. External IDs are returned unchanged. Tabs and newlines are not supported inside fields. The adapter uses a synthetic session and token range because the current lexical scorer reads only payload text and record IDs; it does not interpret session or token metadata.

## Run

```sh
cargo run --locked -p sgf-recall --bin phase1-rank -- records.tsv queries.tsv 5
```

Output is `query_id<TAB>comma-separated-record-ids`. An empty second field means no positive lexical match.

This adapter establishes native execution of the current lexical scorer only. It is not a semantic embedding retriever. The harness must construct numeric IDs in the same order as the lexical external-ID ordering to make tie-break behaviour comparable, and must preserve a manifest mapping between both IDs.
