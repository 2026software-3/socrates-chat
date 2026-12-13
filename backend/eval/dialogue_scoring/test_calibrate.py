import math
import unittest
from calibrate import features, fit, measure, sigmoid, split_groups


class CalibrationTests(unittest.TestCase):
    def rows(self):
        return [{"conversation_id":str(c),"group_id":str(c),"turn_index":t,"accepted":True,
                 "rule_version":"addc-v0.2","parameter_version":"addc-v0.2-initial",
                 "scores":{"p":15,"d":10,"h":999},"progress":"NO_PROGRESS","reason":"threshold_reached",
                 "human_action":"CONTINUE" if t<4 else "STALLED","ready_interval":[4,5]}
                for c in range(60) for t in range(1,6)]

    def test_group_split_and_h_replay(self):
        rows=self.rows(); splits=split_groups(rows,635)
        groups=[{r['group_id'] for r in v} for v in splits.values()]
        self.assertFalse(groups[0]&groups[1] or groups[1]&groups[2] or groups[0]&groups[2])
        self.assertAlmostEqual(features(rows,.65)[3][1][2],.82149375)
        self.assertNotEqual(features(rows,.8)[3][1][2],features(rows,.65)[3][1][2])

    def test_sign_constraints_finite_loss_and_censoring(self):
        data=features(self.rows(),.65)
        theta,bias,info=fit(data,.01,.05,30)
        self.assertTrue(all(v>=0 for v in theta)); self.assertTrue(math.isfinite(info['weighted_log_loss']))
        self.assertEqual(sigmoid(10000),1); self.assertEqual(sigmoid(-10000),0)
        metrics=measure(data,[0,0,0],-100,.9,.99)
        self.assertEqual(metrics['censored_conversations'],60)
        self.assertIsNone(metrics['mean_excess_turns'])


if __name__ == '__main__': unittest.main()
