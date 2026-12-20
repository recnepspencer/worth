"""Rustdoc examples of placeholder values must not hide unfinished work."""
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import check_delivery_guards as guards


class DeliveryGuards(unittest.TestCase):
    def test_valid_placeholder_in_rustdoc_does_not_exempt_other_markers(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "field.rs"
            path.write_text(
                "/// Supply a valid placeholder if zero is excluded.\n"
                "/// A valid placeholder is not implemented.\n"
                "/// placeholder until the implementation lands\n"
                "// valid placeholder\n"
                "todo!()\n",
                encoding="utf-8",
            )
            with patch.object(guards, "iter_repo_files", return_value=[path]):
                findings = guards.scan_placeholder_bans()
            self.assertEqual([f.line_no for f in findings], [2, 3, 4, 5])


if __name__ == "__main__":
    unittest.main()
