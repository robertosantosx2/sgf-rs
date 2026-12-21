//! Native Phase 1 batch adapter for the canonical sgf-recall lexical scorer.
#![forbid(unsafe_code)]

use sgf_core::{MemoryRecord, SessionId, TokenPosition, TokenRange};
use sgf_recall::rank_records;
use std::collections::BTreeMap;
use std::env;
use std::error::Error;
use std::fs::File;
use std::io::{BufRead, BufReader};

type RecordSet = (Vec<MemoryRecord>, BTreeMap<u64, String>);

fn read_records(path: &str) -> Result<RecordSet, Box<dyn Error>> {
    let reader = BufReader::new(File::open(path)?);
    let session = SessionId::new("phase1-evaluation")?;
    let range = TokenRange::new(TokenPosition::new(0), TokenPosition::new(1))?;
    let mut records = Vec::new();
    let mut names = BTreeMap::new();
    for (line_no, line) in reader.lines().enumerate() {
        let line = line?;
        if line.is_empty() {
            continue;
        }
        let mut fields = line.splitn(3, '\t');
        let id = fields
            .next()
            .ok_or("missing numeric record ID")?
            .parse::<u64>()?;
        let name = fields
            .next()
            .ok_or("missing external record ID")?
            .to_owned();
        let text = fields.next().ok_or("missing record text")?;
        if names.insert(id, name).is_some() {
            return Err(format!("duplicate numeric record ID on line {}", line_no + 1).into());
        }
        records.push(MemoryRecord::exact_source(
            id,
            session.clone(),
            range,
            text.as_bytes().to_vec(),
        ));
    }
    Ok((records, names))
}

fn run() -> Result<(), Box<dyn Error>> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    if args.len() != 3 {
        return Err("usage: phase1-rank <records.tsv> <queries.tsv> <limit>".into());
    }
    let limit = args[2].parse::<usize>()?;
    let (records, names) = read_records(&args[0])?;
    let reader = BufReader::new(File::open(&args[1])?);
    for (line_no, line) in reader.lines().enumerate() {
        let line = line?;
        if line.is_empty() {
            continue;
        }
        let (query_id, query_text) = line.split_once('\t').ok_or_else(|| {
            format!(
                "query line {} must contain query_id and query_text",
                line_no + 1
            )
        })?;
        let hits = rank_records(query_text, &records, limit);
        let ids = hits
            .iter()
            .filter_map(|hit| names.get(&hit.record_id))
            .cloned()
            .collect::<Vec<_>>()
            .join(",");
        println!("{query_id}\t{ids}");
    }
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("phase1-rank: {error}");
        std::process::exit(2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_ranker_uses_the_canonical_lexical_scorer() {
        let path =
            std::env::temp_dir().join(format!("sgf-phase1-records-{}.tsv", std::process::id()));
        std::fs::write(&path, "1\trecord-b\trust field\n2\trecord-a\trust memory\n").unwrap();
        let (records, names) = read_records(path.to_str().unwrap()).unwrap();
        let hits = rank_records("RUST", &records, 2);
        let ids = hits
            .iter()
            .map(|hit| names[&hit.record_id].as_str())
            .collect::<Vec<_>>();
        assert_eq!(ids, vec!["record-b", "record-a"]);
        std::fs::remove_file(path).unwrap();
    }
}
