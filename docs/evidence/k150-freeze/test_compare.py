"""Run with python3 -B -m unittest discover -s docs/evidence/k150-freeze."""
import csv
import unittest

from compare import COLUMNS, HERE, compare, observations


class Replay(unittest.TestCase):
    def setUp(self):
        with (HERE / "mixed.csv").open(newline="") as data:
            header, *self.rows = csv.reader(data)
        self.assertEqual(header, COLUMNS)
        self.assertTrue(self.rows)

    def test_wall_time_is_not_device_time(self):
        changed = [row.copy() for row in self.rows]
        changed[0][COLUMNS.index("wall_us")] = "1"
        compare(changed, self.rows)
        changed[0][COLUMNS.index("elapsed")] = "1"
        with self.assertRaisesRegex(ValueError, "changed observations"):
            compare(changed, self.rows)

    def test_missing_repeat_or_changed_order_is_visible(self):
        repeated = [row for row in self.rows if row[:2] == ["cross240468", "Fine"]]
        self.assertEqual(len(repeated), 2)
        with self.assertRaisesRegex(ValueError, "cross240468"):
            compare(repeated[:1], repeated)
        # The totals agree at 240590. Changing just the counter reads must fail.
        row = next(r for r in self.rows if r[:2] == ["cross240590", "Fine"])
        altered = row.copy()
        altered[COLUMNS.index("gaps")] = "0-8"
        with self.assertRaisesRegex(ValueError, "cross240590"):
            compare([altered], [row])

    def test_incomplete_run_cannot_pass(self):
        with self.assertRaisesRegex(ValueError, "Run all 21"):
            observations("test result: ok. 20 passed; 0 failed; 0 ignored; 1 filtered out")
