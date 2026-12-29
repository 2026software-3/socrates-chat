"""Offline request and error handling tests for the public-book search pilot."""

import importlib.util
import unittest
import urllib.error
from pathlib import Path
from unittest.mock import patch

spec = importlib.util.spec_from_file_location(
    "pilot", Path(__file__).with_name("evaluate-book-web-search.py")
)
pilot = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pilot)


class SearchPilotTests(unittest.TestCase):
    def test_brave_request_has_bounded_results_and_secret_header(self):
        req = pilot.request_for("brave", "Synthetic title Author", "synthetic-secret")
        self.assertIn("count=5", req.full_url)
        self.assertNotIn("synthetic-secret", req.full_url)
        self.assertEqual(req.get_header("X-subscription-token"), "synthetic-secret")

    def test_tavily_uses_one_credit_basic_search_without_generated_answer(self):
        import json

        req = pilot.request_for("tavily", "Synthetic title Author", "synthetic-secret")
        body = json.loads(req.data)
        self.assertEqual(body["search_depth"], "basic")
        self.assertEqual(body["max_results"], 5)
        self.assertFalse(body["auto_parameters"])
        self.assertFalse(body["include_answer"])
        self.assertNotIn("synthetic-secret", req.data.decode())

    def test_success_keeps_five_public_results_and_credit_usage(self):
        import io
        import json

        rows = [
            {
                "title": "<b>Synthetic book</b>",
                "url": "https://example.test/book",
                "description": "Public description",
                "content": "Public description",
            }
        ] * 7
        for provider, payload in [
            ("brave", {"web": {"results": rows}}),
            ("tavily", {"results": rows, "usage": {"credits": 1}}),
        ]:
            with self.subTest(provider=provider):
                with patch.object(
                    pilot.urllib.request,
                    "urlopen",
                    return_value=io.BytesIO(json.dumps(payload).encode()),
                ):
                    result = pilot.search(provider, "Synthetic book", "synthetic-secret")
                self.assertIsNone(result["error"])
                self.assertEqual(len(result["results"]), 5)
                self.assertEqual(result["results"][0]["title"], "Synthetic book")
                self.assertNotIn("synthetic-secret", str(result))
                if provider == "tavily":
                    self.assertEqual(result["reported_credits"], 1)

    def test_review_and_json_preserve_case_and_search_evidence(self):
        import json
        import tempfile

        record = {
            "provider": "brave",
            "query": "Synthetic book Author",
            "elapsed_ms": 10,
            "error": None,
            "case": {"id": "synthetic", "expected": "Synthetic book"},
            "results": [
                {
                    "title": "Synthetic book",
                    "url": "https://example.test/book",
                    "snippet": "Public evidence",
                }
            ],
        }
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory)
            pilot.save_report(path, [record])
            self.assertEqual(json.loads((path / "results.json").read_text())["records"], [record])
            report = (path / "review.md").read_text()
            self.assertIn("Synthetic book Author", report)
            self.assertIn("https://example.test/book", report)
            self.assertIn("待填", report)

    def test_provider_errors_exclude_private_error_body(self):
        error = urllib.error.HTTPError(
            "https://synthetic.test", 429, "PRIVATE_PROVIDER_MESSAGE", {}, None
        )
        with patch.object(pilot.urllib.request, "urlopen", side_effect=error):
            result = pilot.search("brave", "Synthetic title", "synthetic-secret")
        self.assertEqual(result["error"], "http_429")
        self.assertNotIn("PRIVATE_", str(result))


if __name__ == "__main__":
    unittest.main()
