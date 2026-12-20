"""Run with python3 -B tests/screen.py. Never connects to a real display."""
import os
import runpy
import unittest
from pathlib import Path
from unittest.mock import patch

screen = runpy.run_path(str(Path(__file__).parents[1] / "src/screen.py"))


class Screen(unittest.TestCase):
    def test_reject(self):
        for args in [[], ["window", "type", ""], ["window", "type", "a" * 81],
                     ["window", "type", "a\nb"], ["desktop", "type", "abc"],
                     ["desktop", "click", "-1", "3"], ["window", "scroll", "0", "0", "left"]]:
            with self.assertRaises(ValueError):
                screen["parse"](args)

    def test_limit(self):
        screen["parse"](["window", "type", "a" * 80])

    @patch.dict(os.environ, DISPLAY=":7", clear=True)
    @patch("subprocess.check_output")
    def test_require_local(self, query):
        good = f"User={os.getuid()}\nType=x11\nDisplay=:7\nActive=yes\nRemote=no\nLockedHint=no"
        query.return_value = good
        screen["require_local"]()
        for bad in ("", "Remote=yes", "Display=:9", "User=-1", "Type=tty",
                    "LockedHint=yes", "Active=no"):
            key = bad.split("=")[0]
            query.return_value = good + "\n" + bad if key else ""
            with self.assertRaises(ValueError):
                screen["require_local"]()
        query.return_value = good
        with patch.dict(os.environ, SSH_CONNECTION="remote"), self.assertRaises(ValueError):
            screen["require_local"]()

    @patch.dict(screen["run"].__globals__, require_local=lambda: None)
    @patch("subprocess.check_output", return_value="960 640")
    @patch("subprocess.run", side_effect=PermissionError)
    def test_deny(self, dialog, query):
        with self.assertRaises(ValueError):
            screen["run"](["desktop", "click", "960", "0"])
        dialog.assert_not_called()
        with self.assertRaises(PermissionError):
            screen["run"](["desktop", "click", "959", "639"])
        self.assertIn("--default-cancel", dialog.call_args.args[0])
        self.assertEqual(query.call_count, 2)


if __name__ == "__main__":
    unittest.main()
