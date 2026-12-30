import runpy
import unittest
from pathlib import Path
from statistics import median

benchmark = runpy.run_path(str(Path(__file__).resolve().parents[1] / 'bin/benchmark'))


class PerformanceGate(unittest.TestCase):
    def result(self, lam, baseline, swi):
        samples = {"LAM": lam, "Baseline": baseline, "SWI": swi}
        return {"samples": samples, "medians": {k: median(v) for k,v in samples.items()}}

    def test_exact_boundary_and_unrounded_regression(self):
        check = benchmark["failures"]
        self.assertFalse(check(self.result([8]*7, [8]*7, [10]*7)))
        self.assertTrue(check(self.result([8.0001]*7, [8]*7, [10]*7)))
        self.assertTrue(check(self.result([7]*7, [6]*7, [10]*7)))

    def test_noise_and_pairwise_reversals_block_success(self):
        result = self.result([1,1,2,2,3,3,3], [3]*7, [1,1,4,4,3,3,4])
        self.assertTrue(benchmark["failures"](result))
        result["medians"].pop("LAM")
        self.assertTrue(benchmark["failures"](result))
