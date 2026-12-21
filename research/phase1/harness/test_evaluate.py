import unittest

from evaluate import evaluate_query, lexical_score, rank_lexical, session_partition, summarize


class EvaluationTests(unittest.TestCase):
    def test_lexical_score_matches_distinct_case_insensitive_substring_contract(self):
        self.assertEqual(lexical_score("Rust rust FIELD", "Rust memory field"), 2)

    def test_rank_is_deterministic_with_record_id_tie_break(self):
        rows = [
            {"record_id": "z", "text": "rust memory", "facts": []},
            {"record_id": "a", "text": "rust field", "facts": []},
        ]
        self.assertEqual([row["record_id"] for row in rank_lexical("rust", rows, 2)], ["a", "z"])

    def test_partition_is_deterministic(self):
        self.assertEqual(session_partition("session-a", 1, 0.2), session_partition("session-a", 1, 0.2))

    def test_unanswerable_query_detects_fact_false_positive(self):
        query = {
            "query_id": "q", "session_id": "s", "distance_bucket": "absent",
            "expected_fact_ids": [], "expected_answers": [], "answerable": False,
        }
        retrieved = [{"record_id": "r", "facts": [{"fact_id": "f", "answer": "secret"}]}]
        result = evaluate_query(query, retrieved, 5)
        self.assertTrue(result["false_positive"])
        self.assertFalse(result["answer_supported"])

    def test_full_context_does_not_report_retrieval_abstention_metrics(self):
        query = {
            "query_id": "q", "session_id": "s", "distance_bucket": "absent",
            "expected_fact_ids": [], "expected_answers": [], "answerable": False,
        }
        retrieved = [{"record_id": "r", "facts": [{"fact_id": "f", "answer": "secret"}]}]
        result = evaluate_query(query, retrieved, 1, retrieval_policy=False)
        self.assertIsNone(result["false_positive"])
        self.assertIsNone(result["abstained"])
        self.assertIsNone(result["answer_supported"])
        self.assertIsNone(summarize([result])["unanswerable_false_positive_rate"])


if __name__ == "__main__":
    unittest.main()
