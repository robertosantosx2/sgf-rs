pub mod app;


pub mod app;

//! Deterministic recall ranking and a policy-driven orbital write gate.
#![forbid(unsafe_code)]

use sgf_core::{MemoryRecord, SgfError};
use std::collections::BTreeSet;

/// A scored record and its auditable lexical overlap.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecallHit {
    /// Identifier of the source record that was scored.
    pub record_id: u64,
    /// Number of distinct query terms found as case-insensitive substrings in the payload.
    pub score: usize,
}

/// Counts distinct, case-insensitive query-term substring matches in a source payload.
/// This is a lexical baseline only; it does not claim semantic understanding.
#[must_use]
pub fn lexical_score(query: &str, record: &MemoryRecord) -> RecallHit {
    let text = String::from_utf8_lossy(&record.payload).to_lowercase();
    let terms = query
        .split_whitespace()
        .map(str::to_lowercase)
        .collect::<BTreeSet<_>>();
    let score = terms
        .iter()
        .filter(|term| text.contains(term.as_str()))
        .count();
    RecallHit {
        record_id: record.id,
        score,
    }
}

/// Scores records and returns the highest lexical matches in deterministic order.
#[must_use]
pub fn rank_records(query: &str, records: &[MemoryRecord], limit: usize) -> Vec<RecallHit> {
    let mut hits = records
        .iter()
        .map(|record| lexical_score(query, record))
        .collect::<Vec<_>>();
    hits.sort_by(|left, right| {
        right
            .score
            .cmp(&left.score)
            .then_with(|| left.record_id.cmp(&right.record_id))
    });
    hits.truncate(limit);
    hits
}

/// Signals supplied by an upstream model/runtime or application-level detector.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WriteSignals {
    /// Normalized surprisal in [0, 1].
    pub surprisal: f32,
    /// Normalized novelty against already persisted content in [0, 1].
    pub novelty: f32,
    /// Whether the source is an explicitly stated fact worth retaining.
    pub explicit_fact: bool,
    /// Whether the source contains an entity/date/identifier signal.
    pub named_entity: bool,
    /// Whether the source is sensitive and should be excluded by default.
    pub sensitive: bool,
}

/// Explicit weights and threshold for the independent write-gate heuristic.
/// Computed scores saturate at `f32::MAX` rather than becoming infinite.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WritePolicy {
    /// Multiplier applied to the normalized surprisal signal.
    pub surprisal_weight: f32,
    /// Multiplier applied to the normalized novelty signal.
    pub novelty_weight: f32,
    /// Additive score bonus for an explicitly stated fact.
    pub explicit_fact_bonus: f32,
    /// Additive score bonus when an entity/date/identifier signal is present.
    pub named_entity_bonus: f32,
    /// Minimum score required for a `Store` decision.
    pub threshold: f32,
}

impl Default for WritePolicy {
    fn default() -> Self {
        Self {
            surprisal_weight: 0.4,
            novelty_weight: 0.3,
            explicit_fact_bonus: 0.5,
            named_entity_bonus: 0.3,
            threshold: 0.65,
        }
    }
}

/// Auditable reasons for a write decision.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WriteReason {
    /// The candidate had a non-zero surprisal signal.
    Surprisal,
    /// The candidate had a non-zero novelty signal.
    Novelty,
    /// The candidate was explicitly marked as a fact.
    ExplicitFact,
    /// The candidate included a named-entity signal.
    NamedEntity,
}

/// Result of evaluating a candidate for orbital persistence.
#[derive(Clone, Debug, PartialEq)]
pub enum WriteDecision {
    /// Persist the candidate because its score reached the configured threshold.
    Store {
        /// Computed score used for the decision.
        score: f32,
        /// Signals that contributed to the score.
        reasons: Vec<WriteReason>,
    },
    /// Reject the candidate because it was marked sensitive.
    SkipSensitive,
    /// Do not persist the candidate because its score was below the threshold.
    SkipBelowThreshold {
        /// Computed score that did not reach the configured threshold.
        score: f32,
    },
}

impl WritePolicy {
    /// Evaluates a candidate. Sensitive content is rejected before scoring.
    ///
    /// # Errors
    ///
    /// Returns [`SgfError::InvalidInput`] if surprisal or novelty is outside [0, 1],
    /// or if a policy weight or threshold is negative or non-finite.
    pub fn evaluate(self, signals: WriteSignals) -> Result<WriteDecision, SgfError> {
        let normalized = [signals.surprisal, signals.novelty];
        let weights = [
            self.surprisal_weight,
            self.novelty_weight,
            self.explicit_fact_bonus,
            self.named_entity_bonus,
            self.threshold,
        ];
        if normalized
            .iter()
            .any(|value| !value.is_finite() || !(0.0..=1.0).contains(value))
        {
            return Err(SgfError::InvalidInput(
                "write signals must be finite and normalized to [0, 1]",
            ));
        }
        if weights
            .iter()
            .any(|value| !value.is_finite() || *value < 0.0)
        {
            return Err(SgfError::InvalidInput(
                "write policy weights and threshold must be finite and non-negative",
            ));
        }
        if signals.sensitive {
            return Ok(WriteDecision::SkipSensitive);
        }

        let mut score = f64::from(signals.surprisal) * f64::from(self.surprisal_weight)
            + f64::from(signals.novelty) * f64::from(self.novelty_weight);
        let mut reasons = Vec::new();
        if signals.surprisal > 0.0 {
            reasons.push(WriteReason::Surprisal);
        }
        if signals.novelty > 0.0 {
            reasons.push(WriteReason::Novelty);
        }
        if signals.explicit_fact {
            score += f64::from(self.explicit_fact_bonus);
            reasons.push(WriteReason::ExplicitFact);
        }
        if signals.named_entity {
            score += f64::from(self.named_entity_bonus);
            reasons.push(WriteReason::NamedEntity);
        }

        let score = score.min(f64::from(f32::MAX)) as f32;
        if score >= self.threshold {
            Ok(WriteDecision::Store { score, reasons })
        } else {
            Ok(WriteDecision::SkipBelowThreshold { score })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sgf_core::{MemoryRecord, SessionId, TokenPosition, TokenRange};

    fn record(id: u64, text: &str) -> MemoryRecord {
        MemoryRecord::exact_source(
            id,
            SessionId::new("recall-test").unwrap(),
            TokenRange::new(TokenPosition::new(id), TokenPosition::new(id + 1)).unwrap(),
            text.as_bytes().to_vec(),
        )
    }

    #[test]
    fn score_is_deterministic_and_case_insensitive() {
        let item = record(9, "Rust memory field");
        assert_eq!(lexical_score("RUST field", &item).score, 2);
    }

    #[test]
    fn repeated_query_terms_are_counted_once() {
        let item = record(10, "rust memory field");
        assert_eq!(lexical_score("rust rust RUST memory", &item).score, 2);
    }

    #[test]
    fn ranking_is_stable_and_respects_limit() {
        let records = [
            record(7, "rust memory"),
            record(2, "rust field"),
            record(4, "rust"),
        ];
        let hits = rank_records("rust", &records, 2);
        assert_eq!(
            hits.iter().map(|hit| hit.record_id).collect::<Vec<_>>(),
            vec![2, 4]
        );
    }

    #[test]
    fn sensitive_candidates_are_skipped_by_default() {
        let decision = WritePolicy::default()
            .evaluate(WriteSignals {
                surprisal: 1.0,
                novelty: 1.0,
                explicit_fact: true,
                named_entity: true,
                sensitive: true,
            })
            .unwrap();
        assert_eq!(decision, WriteDecision::SkipSensitive);
    }

    #[test]
    fn explicit_facts_can_pass_even_with_low_surprisal() {
        let decision = WritePolicy::default()
            .evaluate(WriteSignals {
                surprisal: 0.0,
                novelty: 0.0,
                explicit_fact: true,
                named_entity: true,
                sensitive: false,
            })
            .unwrap();
        assert!(matches!(decision, WriteDecision::Store { .. }));
    }

    #[test]
    fn score_saturates_for_large_finite_policy_weights() {
        let policy = WritePolicy {
            surprisal_weight: f32::MAX,
            novelty_weight: f32::MAX,
            explicit_fact_bonus: f32::MAX,
            named_entity_bonus: f32::MAX,
            threshold: f32::MAX,
        };
        let decision = policy
            .evaluate(WriteSignals {
                surprisal: 1.0,
                novelty: 1.0,
                explicit_fact: true,
                named_entity: true,
                sensitive: false,
            })
            .unwrap();

        assert!(matches!(
            decision,
            WriteDecision::Store { score, .. } if score == f32::MAX && score.is_finite()
        ));
    }

    #[test]
    fn rejects_out_of_range_write_signals() {
        let decision = WritePolicy::default().evaluate(WriteSignals {
            surprisal: 1.1,
            novelty: 0.0,
            explicit_fact: false,
            named_entity: false,
            sensitive: false,
        });
        assert!(decision.is_err());
    }
}
