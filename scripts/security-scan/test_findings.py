import unittest

from findings import BASELINE, load_baseline, new_findings, shallow_scans, to_markdown

CLIENT_ERROR = "A Client Error response code was returned by the server"
SERVER_ERROR = "A Server Error response code was returned by the server"


def report(*alerts):
    return {
        "site": [
            {
                "alerts": [
                    {
                        "pluginid": plugin,
                        "name": name,
                        "riskdesc": "Low (High)",
                        "instances": [
                            {"method": "POST", "uri": uri, "evidence": evidence} for uri in uris
                        ],
                    }
                    for plugin, name, uris, evidence in alerts
                ]
            }
        ]
    }


class NewFindingsTest(unittest.TestCase):
    def setUp(self):
        self.baseline = load_baseline(BASELINE)

    def test_baseline_findings_are_not_reported(self):
        reports = {"student": report(("100000", CLIENT_ERROR, ["http://x/api/topics"], "404"))}
        self.assertEqual(new_findings(reports, self.baseline), {})

    def test_server_errors_are_new_although_they_share_the_rule_id_with_client_errors(self):
        reports = {
            "teacher": report(
                ("100000", CLIENT_ERROR, ["http://x/api/topics"], "404"),
                ("100000", SERVER_ERROR, ["http://x/api/books?q=1"], "500"),
            )
        }
        self.assertEqual(
            new_findings(reports, self.baseline),
            {("100000", SERVER_ERROR, "Low (High)"): {("teacher", "POST", "/api/books → 500")}},
        )

    def test_the_same_finding_from_two_roles_counts_once(self):
        alert = report(("40018", "SQL Injection", ["http://x/api/books"], "'"))
        found = new_findings({"teacher": alert, "admin": alert}, self.baseline)
        text = to_markdown(found, ["admin", "teacher"], [])
        self.assertIn("FAIL-NEW: 1", text)
        self.assertIn("- admin：`POST /api/books`", text)
        self.assertIn("- teacher：`POST /api/books`", text)

    def test_long_lists_are_cut(self):
        uris = [f"http://x/api/books/{n}" for n in range(13)]
        found = new_findings({"admin": report(("1", "X", uris, ""))}, set())
        self.assertIn("- 另有 3 處，見報告", to_markdown(found, ["admin"], []))

    def test_a_scan_that_barely_reached_the_api_is_not_a_pass(self):
        coverage = {
            "student": {"operations": 36, "operations_reached": 32},
            "teacher": {"operations": 62, "operations_reached": 3},
            "admin": {"operations": 0, "operations_reached": 0},
        }
        shallow = shallow_scans(coverage)
        self.assertEqual([s.split("：")[0] for s in shallow], ["teacher", "admin"])
        self.assertIn("結果不可信", to_markdown({}, ["teacher"], shallow))


if __name__ == "__main__":
    unittest.main()
