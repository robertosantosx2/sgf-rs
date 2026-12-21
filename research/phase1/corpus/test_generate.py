import tempfile
import unittest
from pathlib import Path

from generate import build, write_jsonl


class GeneratorTests(unittest.TestCase):
    def test_seed_reproduces_identical_rows(self):
        left = build(17, 3, 4)
        right = build(17, 3, 4)
        self.assertEqual(left, right)

    def test_session_ids_are_stable_and_queries_include_absent_cases(self):
        records, queries = build(9, 2, 3)
        self.assertEqual({row["session_id"] for row in records}, {"session-0000", "session-0001"})
        self.assertEqual(sum(not row["answerable"] for row in queries), 2)

    def test_jsonl_output_is_byte_deterministic(self):
        records, queries = build(23, 2, 2)
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_jsonl(root / "records.jsonl", records)
            first = (root / "records.jsonl").read_bytes()
            write_jsonl(root / "records.jsonl", records)
            self.assertEqual(first, (root / "records.jsonl").read_bytes())


if __name__ == "__main__":
    unittest.main()
