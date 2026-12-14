//! Deterministic multi-seed parameter sweep for the synthetic semantic-field evaluator.
//!
//! Run with `cargo run --release -p sgf-bench --example sweep`.
//! CSV is written to stdout; redirect it to preserve the experiment artifact.
//! This is a vector-level algorithm experiment, not a model benchmark.

use sgf_bench::evaluate_field_attention;
use sgf_field::MergeWeights;

#[derive(Clone, Copy)]
struct Config {
    tokens: usize,
    dimension: usize,
    slots: usize,
    dispersion: f32,
    weights_name: &'static str,
    weights: MergeWeights,
}

struct DeterministicRng(u64);

impl DeterministicRng {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_signed(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let unit = (self.0 >> 40) as f32 / ((1_u32 << 24) - 1) as f32;
        unit.mul_add(2.0, -1.0)
    }
}

fn workload(
    tokens: usize,
    dimension: usize,
    dispersion: f32,
    seed: u64,
) -> (Vec<f32>, Vec<Vec<f32>>, Vec<Vec<f32>>) {
    let mut rng = DeterministicRng::new(seed);
    let query = (0..dimension).map(|_| rng.next_signed()).collect();
    let mut keys = Vec::with_capacity(tokens);
    let mut values = Vec::with_capacity(tokens);

    for token in 0..tokens {
        let cluster = (token % 8) as f32 / 8.0 - 0.4375;
        let key = (0..dimension)
            .map(|_| cluster + dispersion * rng.next_signed())
            .collect();
        let value = (0..dimension).map(|_| rng.next_signed()).collect();
        keys.push(key);
        values.push(value);
    }
    (query, keys, values)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    const REPLICATES: u64 = 5;
    let default_weights = MergeWeights::default();
    let position_heavy = MergeWeights {
        key_distance: 1.0,
        value_distance: 0.25,
        accumulated_dispersion: 0.5,
        relative_position_gap: 1.0,
    };
    let token_counts = [64_usize, 256];
    let dimensions = [4_usize, 16];
    let slot_budgets = [4_usize, 16, 64];
    let dispersions = [0.05_f32, 1.0_f32];
    let weight_profiles = [
        ("default", default_weights),
        ("position_heavy", position_heavy),
    ];

    println!(
        "replicate,seed,tokens,dimension,slots,dispersion,weights,resident_slots,represented_tokens,compression_ratio,max_abs_error,mse"
    );
    for tokens in token_counts {
        for dimension in dimensions {
            for dispersion in dispersions {
                let workload_seed = 0x5347_4600_u64
                    ^ (tokens as u64).rotate_left(7)
                    ^ (dimension as u64).rotate_left(19)
                    ^ u64::from(dispersion.to_bits());
                for replicate in 0..REPLICATES {
                    let seed = workload_seed
                        ^ replicate
                            .wrapping_add(1)
                            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                            .rotate_left(23);
                    let (query, keys, values) = workload(tokens, dimension, dispersion, seed);
                    for slots in slot_budgets {
                        for (weights_name, weights) in weight_profiles {
                            let config = Config {
                                tokens,
                                dimension,
                                slots,
                                dispersion,
                                weights_name,
                                weights,
                            };
                            let result = evaluate_field_attention(
                                &query,
                                &keys,
                                &values,
                                config.slots,
                                config.weights,
                            )?;
                            let compression_ratio =
                                config.tokens as f64 / result.resident_slots as f64;
                            println!(
                                "{replicate},{seed},{},{},{},{:.6},{},{},{},{:.6},{:.9e},{:.9e}",
                                config.tokens,
                                config.dimension,
                                config.slots,
                                config.dispersion,
                                config.weights_name,
                                result.resident_slots,
                                result.represented_tokens,
                                compression_ratio,
                                result.error.max_absolute_error,
                                result.error.mean_squared_error
                            );
                        }
                    }
                }
            }
        }
    }
    Ok(())
}
