//! Validate and summarize the CSV emitted by the `sweep` example.
//!
//! Run with:
//! `cargo run --release -p sgf-bench --example analyze_sweep -- sgf-field-sweep.csv`
//! Pass `-` or omit the path to read standard input.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, BufRead, BufReader};
use std::path::Path;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct GroupKey {
    tokens: usize,
    dimension: usize,
    slots: usize,
    dispersion: String,
    weights: String,
}

#[derive(Clone, Debug)]
struct Row {
    replicate: u64,
    seed: u64,
    key: GroupKey,
    resident_slots: usize,
    represented_tokens: u64,
    compression_ratio: f64,
    max_abs_error: f64,
    mse: f64,
}

fn parse<T: std::str::FromStr>(value: &str, field: &str, line: usize) -> Result<T, String> {
    value
        .parse()
        .map_err(|_| format!("line {line}: invalid {field}: {value:?}"))
}

fn parse_row(line: &str, line_number: usize) -> Result<Row, String> {
    let fields = line.split(',').collect::<Vec<_>>();
    if fields.len() != 12 {
        return Err(format!(
            "line {line_number}: expected 12 columns, found {}",
            fields.len()
        ));
    }
    let row = Row {
        replicate: parse(fields[0], "replicate", line_number)?,
        seed: parse(fields[1], "seed", line_number)?,
        key: GroupKey {
            tokens: parse(fields[2], "tokens", line_number)?,
            dimension: parse(fields[3], "dimension", line_number)?,
            slots: parse(fields[4], "slots", line_number)?,
            dispersion: fields[5].to_owned(),
            weights: fields[6].to_owned(),
        },
        resident_slots: parse(fields[7], "resident_slots", line_number)?,
        represented_tokens: parse(fields[8], "represented_tokens", line_number)?,
        compression_ratio: parse(fields[9], "compression_ratio", line_number)?,
        max_abs_error: parse(fields[10], "max_abs_error", line_number)?,
        mse: parse(fields[11], "mse", line_number)?,
    };
    if row.key.tokens == 0
        || row.key.dimension == 0
        || row.key.slots == 0
        || row.resident_slots == 0
        || row.resident_slots > row.key.slots
        || row.represented_tokens != row.key.tokens as u64
    {
        return Err(format!(
            "line {line_number}: inconsistent shape or slot counts"
        ));
    }
    if [row.compression_ratio, row.max_abs_error, row.mse]
        .iter()
        .any(|value| !value.is_finite() || *value < 0.0)
    {
        return Err(format!(
            "line {line_number}: metrics must be finite and non-negative"
        ));
    }
    let expected_ratio = row.key.tokens as f64 / row.resident_slots as f64;
    if (row.compression_ratio - expected_ratio).abs() > 1e-5 {
        return Err(format!(
            "line {line_number}: compression ratio does not match slot counts"
        ));
    }
    Ok(row)
}

fn percentile(sorted: &[f64], percentile: usize) -> f64 {
    let rank = (percentile * sorted.len()).div_ceil(100).max(1);
    sorted[rank - 1]
}

fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / values.len() as f64
}

fn summarize<R: BufRead>(reader: R) -> Result<String, String> {
    let mut lines = reader.lines();
    let header = lines
        .next()
        .ok_or_else(|| "input is empty".to_owned())?
        .map_err(|error| error.to_string())?;
    let expected = "replicate,seed,tokens,dimension,slots,dispersion,weights,resident_slots,represented_tokens,compression_ratio,max_abs_error,mse";
    if header.trim_end_matches('\r') != expected {
        return Err("unexpected CSV header; use output from the sweep example".to_owned());
    }

    let mut groups: BTreeMap<GroupKey, Vec<Row>> = BTreeMap::new();
    let mut paired_seeds: BTreeMap<(usize, usize, String, u64), u64> = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let mut row_count = 0_usize;

    for (index, line) in lines.enumerate() {
        let line_number = index + 2;
        let line = line.map_err(|error| error.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let row = parse_row(&line, line_number)?;
        let identity = (row.key.clone(), row.replicate);
        if !seen.insert(identity) {
            return Err(format!(
                "line {line_number}: duplicate replicate for configuration"
            ));
        }
        let paired_key = (
            row.key.tokens,
            row.key.dimension,
            row.key.dispersion.clone(),
            row.replicate,
        );
        if let Some(seed) = paired_seeds.insert(paired_key, row.seed) {
            if seed != row.seed {
                return Err(format!(
                    "line {line_number}: paired configurations use different seeds"
                ));
            }
        }
        groups.entry(row.key.clone()).or_default().push(row);
        row_count += 1;
    }

    if row_count == 0 {
        return Err("CSV contains no data rows".to_owned());
    }
    let mut output = String::from(
        "tokens,dimension,slots,dispersion,weights,n,mean_max_abs_error,p50_max_abs_error,p95_max_abs_error,max_max_abs_error,mean_mse,p50_mse,p95_mse,max_mse\n",
    );
    for (key, rows) in groups {
        let mut errors = rows.iter().map(|row| row.max_abs_error).collect::<Vec<_>>();
        let mut mses = rows.iter().map(|row| row.mse).collect::<Vec<_>>();
        errors.sort_by(f64::total_cmp);
        mses.sort_by(f64::total_cmp);
        output.push_str(&format!(
            "{},{},{},{},{},{},{:.9e},{:.9e},{:.9e},{:.9e},{:.9e},{:.9e},{:.9e},{:.9e}\n",
            key.tokens,
            key.dimension,
            key.slots,
            key.dispersion,
            key.weights,
            rows.len(),
            mean(&errors),
            percentile(&errors, 50),
            percentile(&errors, 95),
            errors[errors.len() - 1],
            mean(&mses),
            percentile(&mses, 50),
            percentile(&mses, 95),
            mses[mses.len() - 1],
        ));
    }
    Ok(output)
}

fn run() -> Result<(), String> {
    let path = std::env::args().nth(1);
    let output = match path.as_deref() {
        None | Some("-") => summarize(io::stdin().lock())?,
        Some(path) => {
            let file = std::fs::File::open(Path::new(path))
                .map_err(|error| format!("cannot open {path}: {error}"))?;
            summarize(BufReader::new(file))?
        }
    };
    print!("{output}");
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("sweep analysis failed: {error}");
        std::process::exit(2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "replicate,seed,tokens,dimension,slots,dispersion,weights,resident_slots,represented_tokens,compression_ratio,max_abs_error,mse";

    fn row(replicate: u64, seed: u64, slots: usize, weights: &str) -> String {
        format!(
            "{replicate},{seed},64,4,{slots},0.050000,{weights},{slots},64,{:.6},1.0e-2,2.0e-4",
            64.0 / slots as f64
        )
    }

    #[test]
    fn summarizes_sorted_groups_and_percentiles() {
        let csv = format!(
            "{HEADER}\n{}\n{}\n{}\n",
            row(0, 7, 4, "default"),
            row(1, 8, 4, "default"),
            row(0, 7, 16, "default"),
        );
        let summary = summarize(csv.as_bytes()).unwrap();
        assert!(summary.contains("64,4,4,0.050000,default,2,"));
        assert!(summary.contains("64,4,16,0.050000,default,1,"));
    }

    #[test]
    fn rejects_non_finite_metrics() {
        let csv = format!("{HEADER}\n0,7,64,4,4,0.050000,default,4,64,16,NaN,0.0\n");
        assert!(summarize(csv.as_bytes()).unwrap_err().contains("finite"));
    }

    #[test]
    fn rejects_duplicate_replicates() {
        let data = row(0, 7, 4, "default");
        let csv = format!("{HEADER}\n{data}\n{data}\n");
        assert!(summarize(csv.as_bytes()).unwrap_err().contains("duplicate"));
    }

    #[test]
    fn rejects_mismatched_paired_seeds() {
        let csv = format!(
            "{HEADER}\n{}\n{}\n",
            row(0, 7, 4, "default"),
            row(0, 9, 16, "default"),
        );
        assert!(
            summarize(csv.as_bytes())
                .unwrap_err()
                .contains("different seeds")
        );
    }
}
