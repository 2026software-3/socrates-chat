import unittest
from evaluate import evaluate


class EvaluationTests(unittest.TestCase):
    def test_observed_endings_censoring_aligned_f1_duplicates_and_measurements(self):
        rows=[{"conversation_id":"a","turn_index":i,"accepted":True,"candidate":"EXPLORING" if i<2 else "CONVERGE_READY",
               "human_action":"CONTINUE" if i<2 else "READY","ready_interval":[2,3],"stop_interval":[3,5]} for i in range(1,5)]
        rows[-1].update(actual_end_turn=4,actual_end_reason="NATURAL_CONVERGENCE",latency_ms=20,token_measurement="provider",original_input_tokens=100,
                        predicted_event_keys=["e1","e2"],gold_event_keys=["e1","e3"],predicted_branch_links=[["e1","b1"]],gold_branch_links=[["e1","b1"]])
        rows[1].update(candidate_before="CONVERGE_READY",opened_new_topic=True,new_scored_fact_keys=["f1"])
        rows[2].update(candidate_before="CONVERGE_READY",opened_new_topic=False,new_scored_fact_keys=["f1"],latency_ms=10,token_measurement="estimate",exploration_input_tokens=400)
        rows.extend([{"conversation_id":"b","turn_index":i,"accepted":True,"candidate":"CONVERGE_READY","ready_interval":[2,3],"stop_interval":[3,4],
                      "actual_end_turn":2,"actual_end_reason":"STALLED"} for i in range(1,3)])
        rows.append({"conversation_id":"c","turn_index":1,"accepted":True,"candidate":"EXPLORING","stop_interval":[2,3]})
        report=evaluate(rows)
        self.assertEqual(report['premature_stop_rate'],.5);self.assertEqual(report['ending_censored'],1)
        self.assertEqual(report['ready_to_end_delay']['mean'],1.5);self.assertEqual(report['ready_new_topic_rate'],.5)
        self.assertEqual(report['event_identification']['f1'],.5);self.assertEqual(report['branch_linkage']['f1'],1.)
        self.assertEqual(report['duplicate_scoring']['rate'],.5);self.assertEqual(report['latency_ms']['p95'],20)
        self.assertEqual(report['tokens']['estimate']['totals']['exploration_input_tokens'],400)
        self.assertIsNone(report['tokens']['provider']['totals']['exploration_input_tokens'])

    def test_manual_end_excluded_from_automatic_stop_metrics_and_missing_stays_null(self):
        report=evaluate([{"conversation_id":"a","turn_index":1,"accepted":False,"actual_end_turn":1,"actual_end_reason":"USER_REQUEST","stop_interval":[2,3]}])
        self.assertEqual(report['user_requested_ends'],1);self.assertIsNone(report['premature_stop_rate'])
        self.assertIsNone(report['event_identification']['f1']);self.assertIsNone(report['latency_ms']['p95'])

    def test_invalid_or_incomplete_observations_are_rejected(self):
        for row in [{"conversation_id":"a","turn_index":2},{"conversation_id":"a","turn_index":1,"actual_end_turn":3},
                    {"conversation_id":"a","turn_index":1,"latency_ms":float('nan')},
                    {"conversation_id":"a","turn_index":True},
                    {"conversation_id":"a","turn_index":1,"actual_end_turn":1}]:
            with self.assertRaises(ValueError):evaluate([row])


if __name__ == '__main__':unittest.main()
