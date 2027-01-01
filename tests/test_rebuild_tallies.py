import unittest

from scripts.rebuild_tallies import update


class TallyRebuild(unittest.TestCase):
    def test_only_the_exact_roll_gets_the_verified_decision(self):
        old = dict(year=2025, number=372, url="roll372", choice="Yea")
        source = dict(old, measure="H.R. 1", vp="JD Vance · Yea", vp_choice="Yea",
                      details=dict(ayes=51, noes=50, member_tie=50))
        other = dict(year=2026, number=372, url="other", details=dict(ayes=52, noes=48))
        bills = {(2025, 372): source, (2026, 372): other}
        evidence = dict(old, vp=source["vp"], weight=0.7, details=dict(ayes=50, noes=48))
        snapshot = dict(axes=[dict(positive=[evidence], negative=[other])],
                        vice_presidents=[dict(name="JD Vance", rolls=[old])])
        self.assertTrue(update(snapshot, bills))
        self.assertEqual(evidence["details"], source["details"])
        self.assertEqual(evidence["weight"], 0.7)
        self.assertEqual(old["details"], source["details"])
        self.assertEqual(other["details"], dict(ayes=52, noes=48))
        self.assertFalse(update(snapshot, bills))
        old["url"] = "wrong"
        with self.assertRaisesRegex(ValueError, "Roll URL mismatch"):
            update(snapshot, bills)
