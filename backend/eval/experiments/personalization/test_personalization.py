import unittest

from assess import summarize, title_key
from run import HERE, ROOT, cases, schedule


class ExperimentTests(unittest.TestCase):
    def test_production_matches_arm_b(self):
        production = ROOT / "backend/src/books/recommendations"
        focus = (HERE / "focus.txt").read_text()
        self.assertEqual((production / "focus.txt").read_text(), focus)
        for name in ("selection_prompt.txt", "proposal_prompt.txt"):
            self.assertNotIn(focus, (production / name).read_text())

    def test_design(self):
        data = cases()
        self.assertEqual(len({d["topic"] for d in data}), 5)
        self.assertEqual(len({tuple(d["turns"]) for d in data}), 20)
        self.assertEqual(len(set(schedule())), 180)
        for i in range(0, 20, 4):
            topic = data[i : i + 4]
            self.assertEqual(len({(d["topic"], d["teacher"]) for d in topic}), 1)
            self.assertEqual(len({d["question"] for d in topic}), 4)

    def test_swap_and_repeat(self):
        a, b = ("甲", "A"), ("乙", "B")

        def run(i, title):
            return dict(
                reader=i,
                topic=0,
                ok=True,
                books=1,
                titles=[title],
                input=1,
                output=1,
                embedding=0,
                external=0,
                seconds=1,
                google=0,
                brave=0,
                library=0,
                errors={},
            )

        rows = [run(0, a), run(0, a), run(1, b), run(1, b)]
        scores = {(0, a): [3, 0, 0, 0], (0, b): [0, 3, 0, 0]}
        v = summarize(rows, scores)
        self.assertEqual(v["advantage"], 3)
        self.assertEqual(v["gap"], 1)
        v = summarize([run(i, a) for i in (0, 0, 1, 1)], {(0, a): [2] * 4})
        self.assertEqual(v["advantage"], 0)
        self.assertEqual(v["gap"], 0)

    def test_title(self):
        self.assertEqual(title_key("正義：一場思辨之旅【新版】"), title_key("正義: 一場思辨之旅"))
