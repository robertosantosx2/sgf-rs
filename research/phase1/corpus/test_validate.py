import tempfile
import unittest
from pathlib import Path

from generate import build, write_jsonl
from validate import validate_corpus


class CorpusValidationTests(unittest.TestCase):
    def write_fixture(self, root: Path):
        records, queries = build(17, 20, 2)
        records_path = root / "records.jsonl"
        queries_path = root / "queries.jsonl"
        write_jsonl(records_path, records)
        write_jsonl(queries_path, queries)
        return records_path, queries_path

    def test_schema_references_and_conversation_split_validate(self):
        with tempfile.TemporaryDirectory() as tmp:
            records, queries = self.write_fixture(Path(tmp))
            result = validate_corpus(records, queries, 17, 0.2)
            self.assertEqual(result["conversation_count"], 20)
            self.assertEqual(result["answerable_query_count"], 40)
            self.assertEqual(result["unanswerable_query_count"], 20)
            self.assertFalse(set(result["development_session_ids"]) & set(result["heldout_session_ids"]))
            self.assertEqual(len(result["input_sha256"]["records.jsonl"]), 64)

    def test_missing_fact_reference_is_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            records, queries = self.write_fixture(root)
            rows = [line for line in queries.read_text(encoding="utf-8").splitlines()]
            import json
            query = json.loads(rows[0])
            if query["answerable"]:
                query["expected_fact_ids"] = ["missing-fact"]
                query["expected_answers"] = ["missing-answer"]
                rows[0] = json.dumps(query)
                queries.write_text("\n".join(rows) + "\n", encoding="utf-8")
                with self.assertRaisesRegex(ValueError, "missing session facts"):
                    validate_corpus(records, queries, 17, 0.2)

    def test_split_rejects_invalid_fraction(self):
        with tempfile.TemporaryDirectory() as tmp:
            records, queries = self.write_fixture(Path(tmp))
            with self.assertRaisesRegex(ValueError, "strictly between"):
                validate_corpus(records, queries, 17, 1.0)


if __name__ == "__main__":
    unittest.main()
