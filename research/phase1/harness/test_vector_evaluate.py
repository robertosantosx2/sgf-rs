import unittest

from vector_evaluate import exact_rank, validate_embeddings


class VectorEvaluationTests(unittest.TestCase):
    def embedding(self, identity, vector, query=False):
        row = {
            "schema_version": 1,
            "session_id": "session-a",
            "embedding_model": "test-embedding",
            "embedding_revision": "immutable-revision",
            "dimension": 2,
            "normalized": True,
            "vector": vector,
        }
        row["query_id" if query else "record_id"] = identity
        return row

    def test_exact_vector_ranking_is_deterministic(self):
        rows = [
            self.embedding("record-b", [0.0, 1.0]),
            self.embedding("record-a", [1.0, 0.0]),
        ]
        self.assertEqual(exact_rank([1.0, 0.0], rows, 2), ["record-a", "record-b"])

    def test_rejects_mixed_embedding_revisions(self):
        record = self.embedding("record-a", [1.0, 0.0])
        query = self.embedding("query-a", [1.0, 0.0], query=True)
        query["embedding_revision"] = "different-revision"
        with self.assertRaises(ValueError):
            validate_embeddings([record], [query])

    def test_rejects_dimension_mismatch(self):
        record = self.embedding("record-a", [1.0, 0.0])
        query = self.embedding("query-a", [1.0], query=True)
        with self.assertRaises(ValueError):
            validate_embeddings([record], [query])


if __name__ == "__main__":
    unittest.main()
