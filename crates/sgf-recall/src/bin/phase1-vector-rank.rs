//! Native Phase 1 adapter for the SGF vector field using externally supplied embeddings.
#![forbid(unsafe_code)]

use sgf_core::{SessionId, TokenPosition, TokenRange};
use sgf_field::{MergeWeights, Provenance, SemanticField, TokenObservation};
use std::env;
use std::error::Error;
use std::fs::File;
use std::io::{BufRead, BufReader};

fn parse_vector(value: &str) -> Result<Vec<f32>, Box<dyn Error>> {
    let vector = value
        .split(',')
        .map(str::parse::<f32>)
        .collect::<Result<Vec<_>, _>>()?;
    if vector.is_empty() || vector.iter().any(|component| !component.is_finite()) {
        return Err("embedding vector must be non-empty and finite".into());
    }
    Ok(vector)
}

fn rank_field(
    field: &SemanticField,
    query: &[f32],
    limit: usize,
) -> Result<Vec<u64>, Box<dyn Error>> {
    let mut ranked = field
        .wells()
        .iter()
        .map(|well| Ok((well.logit(query)?, well.provenance())))
        .collect::<Result<Vec<_>, sgf_core::SgfError>>()?;
    ranked.sort_by(|left, right| {
        right
            .0
            .total_cmp(&left.0)
            .then_with(|| left.1[0].record_id.cmp(&right.1[0].record_id))
    });
    let mut ids = Vec::new();
    for (_, provenance) in ranked {
        for source in provenance {
            ids.push(source.record_id);
            if ids.len() == limit {
                return Ok(ids);
            }
        }
    }
    Ok(ids)
}

fn run() -> Result<(), Box<dyn Error>> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    if args.len() != 4 {
        return Err(
            "usage: phase1-vector-rank <records.tsv> <queries.tsv> <max-slots> <limit>".into(),
        );
    }
    let max_slots = args[2].parse::<usize>()?;
    let limit = args[3].parse::<usize>()?;
    if max_slots == 0 || limit == 0 {
        return Err("max-slots and limit must be positive".into());
    }

    let reader = BufReader::new(File::open(&args[0])?);
    let session = SessionId::new("phase1-vector-evaluation")?;
    let mut field: Option<SemanticField> = None;
    for (line_no, line) in reader.lines().enumerate() {
        let line = line?;
        if line.is_empty() {
            continue;
        }
        let mut columns = line.splitn(3, '\t');
        let record_id = columns
            .next()
            .ok_or("missing numeric record ID")?
            .parse::<u64>()?;
        let position = columns
            .next()
            .ok_or("missing token position")?
            .parse::<u64>()?;
        let vector = parse_vector(columns.next().ok_or("missing embedding vector")?)?;
        if field.is_none() {
            field = Some(SemanticField::new(
                max_slots,
                vector.len(),
                vector.len(),
                MergeWeights::default(),
            )?);
        }
        let end = position.checked_add(1).ok_or("token position overflow")?;
        let range = TokenRange::new(
            TokenPosition::new(position),
            TokenPosition::new(end),
        )?;
        let observation = TokenObservation {
            key: vector.clone(),
            value: vector,
            position: TokenPosition::new(position),
            provenance: Provenance {
                record_id,
                session: session.clone(),
                range,
            },
        };
        field
            .as_mut()
            .ok_or("semantic field was not initialized")?
            .ingest(observation)
            .map_err(|error| format!("record line {}: {error}", line_no + 1))?;
    }
    let field = field.ok_or("records file is empty")?;

    let reader = BufReader::new(File::open(&args[1])?);
    for (line_no, line) in reader.lines().enumerate() {
        let line = line?;
        if line.is_empty() {
            continue;
        }
        let (query_id, vector_text) = line.split_once('\t').ok_or_else(|| {
            format!(
                "query line {} must contain query_id and embedding vector",
                line_no + 1
            )
        })?;
        let query = parse_vector(vector_text)?;
        let ids = rank_field(&field, &query, limit)?
            .iter()
            .map(u64::to_string)
            .collect::<Vec<_>>()
            .join(",");
        println!("{query_id}\t{ids}");
    }
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("phase1-vector-rank: {error}");
        std::process::exit(2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sgf_field::SemanticField;

    fn observation(id: u64, position: u64, key: Vec<f32>) -> TokenObservation {
        let session = SessionId::new("vector-test").unwrap();
        let range = TokenRange::new(
            TokenPosition::new(position),
            TokenPosition::new(position + 1),
        )
        .unwrap();
        TokenObservation {
            value: key.clone(),
            key,
            position: TokenPosition::new(position),
            provenance: Provenance {
                record_id: id,
                session,
                range,
            },
        }
    }

    #[test]
    fn vector_ranker_preserves_source_provenance_after_merge() {
        let mut field = SemanticField::new(1, 2, 2, MergeWeights::default()).unwrap();
        field.ingest(observation(7, 0, vec![1.0, 0.0])).unwrap();
        field.ingest(observation(8, 1, vec![0.9, 0.1])).unwrap();
        let ids = rank_field(&field, &[1.0, 0.0], 2).unwrap();
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&7));
        assert!(ids.contains(&8));
    }

    #[test]
    fn vector_parser_rejects_non_finite_components() {
        assert!(parse_vector("1.0,NaN").is_err());
    }
}
