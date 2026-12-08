import unittest
from audit_experiments import axis_totals, calculate_f, compare

class ExperimentsTest(unittest.TestCase):
    def setUp(self):
        self.parameters=dict(theta_p=1,theta_d=3,theta_h=4,bias=-2,tau_p=40,tau_d=20,ready_threshold=.7,stagnation_threshold=.8,branch_max=100,event_weights=[5,10,15,15,10,20])
    def test_raw_survives_axis_cap_and_global_has_no_cap(self):
        branches=[dict(id='a',status='active'),dict(id='b',status='active')]
        events=[dict(branch=b,active=True,kind='NEW_REASON',proposition=str(i)) for b in ['a','b'] for i in range(12)]
        raw,capped=axis_totals(branches,events,self.parameters)
        self.assertEqual(sum(raw.values()),240)
        self.assertEqual(sum(capped.values()),200)
        uncapped=axis_totals(branches,events,dict(self.parameters,uncapped_axes=True))
        self.assertEqual(uncapped[0],uncapped[1])
        self.assertEqual(sum(uncapped[1].values()),240)
        events.append(dict(events[0],proposition='  0  '))
        self.assertEqual(axis_totals(branches,events,self.parameters),(raw,capped))
    def test_theta_over_one_is_valid_and_increases_f(self):
        a=calculate_f(100,20,.5,self.parameters)
        b=calculate_f(100,20,.5,dict(self.parameters,theta_p=1.2))
        self.assertGreater(b,a)
        self.assertAlmostEqual(calculate_f(100,20,.8772479713822599,self.parameters),.6296102646622568)
    def test_failed_turn_stays_gap_and_equivalent_groups_are_explicit(self):
        state=dict(branches=[dict(id='a',status='active')],events=[dict(branch='a',active=True,kind='CORE_CLAIM',proposition='choice')],after=dict(p=5,d=0,h=0,f=0))
        report=compare(dict(snapshot=dict(parameters=self.parameters),evaluations=[dict(revision=1,accepted=True,reason="ok",debug=state),dict(revision=2,accepted=False,reason="invalid",debug=state)]))
        self.assertIsNone(report['groups']['A']['rows'][1]['f'])
        self.assertEqual(report['groups']['A']['rows'],report['groups']['D']['rows'])
        self.assertEqual(report['groups']['C']['equivalent_to'],'A')


    def test_partial_evidence_never_fills_unknown_h_f_or_readiness(self):
        state=dict(branches=[dict(id='a',status='active')],events=[dict(branch='a',active=True,kind='CORE_CLAIM',proposition='choice')],after=dict(p=5,d=0,h=.9,f=.9),progress_observed=False)
        report=compare(dict(snapshot=dict(parameters=self.parameters),evaluations=[dict(revision=1,accepted=True,reason='partial',debug=state)]))
        row=report['groups']['A']['rows'][0]
        self.assertEqual(row['p_total'],5)
        self.assertIsNone(row['h']);self.assertIsNone(row['f']);self.assertIsNone(row['ready'])
        self.assertIsNone(report['groups']['A']['first_ready_turn'])

if __name__=='__main__':unittest.main()
