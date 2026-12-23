import unittest

from evaluate import evaluate_query, summarize


class AnswerQualityMetricTests(unittest.TestCase):
    def test_exact_match_fact_f1_and_provenance_are_reported(self):
        query = {
            "query_id": "q1",
            "session_id": "s1",
            "distance_bucket": "near",
            "expected_fact_ids": ["f1", "f2"],
            "expected_answers": ["Alpha value", "Beta-42"],
            "answerable": True,
        }
        retrieved = [
            {"record_id": "r1", "facts": [{"fact_id": "f1", "answer": "alpha value"}]},
            {"record_id": "r2", "facts": [{"fact_id": "f2", "answer": "Beta 42"}]},
        ]
        result = evaluate_query(query, retrieved, 5)
        self.assertTrue(result["exact_match"])
        self.assertEqual(result["fact_f1"], 1.0)
        self.assertEqual(result["provenance_coverage"], 1.0)
        summary = summarize([result])
        self.assertEqual(summary["exact_match"], 1.0)
        self.assertEqual(summary["fact_f1"], 1.0)
        self.assertEqual(summary["provenance_coverage"], 1.0)

    def test_partial_fact_retrieval_reduces_f1_and_provenance(self):
        query = {
            "query_id": "q2",
            "session_id": "s1",
            "distance_bucket": "far",
            "expected_fact_ids": ["f1", "f2"],
            "expected_answers": ["one", "two"],
            "answerable": True,
        }
        retrieved = [
            {"record_id": "r1", "facts": [{"fact_id": "f1", "answer": "one"}]},
            {"record_id": "r3", "facts": [{"fact_id": "noise", "answer": "noise"}]},
        ]
        result = evaluate_query(query, retrieved, 5)
        self.assertFalse(result["exact_match"])
        self.assertEqual(result["fact_f1"], 0.5)
        self.assertEqual(result["provenance_coverage"], 0.5)

    def test_unanswerable_exact_abstention_requires_no_returned_evidence(self):
        query = {
            "query_id": "q3",
            "session_id": "s2",
            "distance_bucket": "absent",
            "expected_fact_ids": [],
            "expected_answers": [],
            "answerable": False,
        }
        clean = evaluate_query(query, [], 5)
        false_positive = evaluate_query(
            query,
            [{"record_id": "r1", "facts": [{"fact_id": "f1", "answer": "invented"}]}],
            5,
        )
        self.assertTrue(clean["exact_match"])
        self.assertFalse(false_positive["exact_match"])
        self.assertEqual(summarize([clean])["unanswerable_exact_abstention_rate"], 1.0)

    def test_unanswerable_evidence_without_answer_text_is_not_abstention(self):
        query = {
            "query_id": "q4",
            "session_id": "s3",
            "distance_bucket": "absent",
            "expected_fact_ids": [],
            "expected_answers": [],
            "answerable": False,
        }
        retrieved = [
            {"record_id": "r1", "facts": [{"fact_id": "f1", "answer": ""}]},
        ]
        result = evaluate_query(query, retrieved, 5)
        self.assertFalse(result["exact_match"])
        self.assertTrue(result["false_positive"])


if __name__ == "__main__":
    unittest.main()
