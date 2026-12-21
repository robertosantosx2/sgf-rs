import tempfile
import unittest
from pathlib import Path

from generate_embeddings import sha256, write_jsonl


class EmbeddingArtifactTests(unittest.TestCase):
    def test_jsonl_output_and_checksum_are_stable(self):
        rows = [{"record_id": "r1", "vector": [0.25, 0.75]}]
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "embeddings.jsonl"
            write_jsonl(path, rows)
            first = path.read_bytes()
            checksum = sha256(path)
            write_jsonl(path, rows)
            self.assertEqual(first, path.read_bytes())
            self.assertEqual(checksum, sha256(path))


if __name__ == "__main__":
    unittest.main()
