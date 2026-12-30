"""The scan demo against the running service and a fake VTA: connect from a code, with no VTA named."""

import sys
import time
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import scan_demo  # noqa: E402
from rig import Rig  # noqa: E402
from vta_connect import ConnectError  # noqa: E402


class ScanDemo(unittest.TestCase):
    def setUp(self):
        self.rig = Rig()
        self.addCleanup(self.rig.close)
        self.client = self.rig.client
        self.lines: "list[str]" = []

    def scanned(self, kind):
        """The demo's flow, with the fake VTA standing in for the person who scans and approves."""
        links = []

        def person(scan):
            links.append(scan["link"])
            self.rig.control("fetch" if kind == "open" else "answer", {"link": scan["link"]})
            # The request is at the VTA once the scan says so.
            state = self.client.wait_for_scan(scan["scan"], 2)
            self.assertIn(state["state"], ("bound", "answered"))
            self.rig.control("decide", {"index": 0, "decision": "approve"})

        conn = scan_demo.connect(self.client, kind, self.lines.append, person, wait_seconds=2)
        self.assertEqual((conn["state"], conn["confirmed"], conn["vta"]), ("granted", False, self.rig.vta_did))
        self.assertIn("  " + links[0], self.lines)
        return conn

    def confirms(self, kind):
        conn = self.scanned(kind)
        self.assertTrue(scan_demo.review(self.client, conn, lambda _: "y", self.lines.append))
        self.assertFalse(self.client.query(conn["id"], scan_demo.PURPOSE)["displayOnly"])

    def test_one_scan_connects_and_waits_for_the_confirm(self):
        self.confirms("open")

    def test_connect_scan_connects_and_waits_for_the_confirm(self):
        self.confirms("connect")

    def test_answering_no_gives_the_connection_up(self):
        conn = self.scanned("open")
        self.assertFalse(scan_demo.review(self.client, conn, lambda _: "n", self.lines.append))
        with self.assertRaises(ConnectError) as first:
            self.client.query(conn["id"], scan_demo.PURPOSE)
        time.sleep(2.5)  # the service's sweep closes the scan's listener; the ended connection reads the same
        with self.assertRaises(ConnectError) as again:
            self.client.query(conn["id"], scan_demo.PURPOSE)
        self.assertEqual((again.exception.code, again.exception.reason),
                         (first.exception.code, first.exception.reason))
        self.assertEqual(self.rig.state()["writes"], 0)


if __name__ == "__main__":
    unittest.main()
