from __future__ import annotations

import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CHECKER = ROOT / "scripts/ci/check_workspace_rust_line_caps.sh"


class WorkspaceRustLineCapTests(unittest.TestCase):
    def test_workspace_scope_includes_all_member_roots(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            paths = [f"{member}/example/src/lib.rs" for member in ("crates", "courts", "packages")]
            for path in paths:
                app = root / path
                app.parent.mkdir(parents=True)
                app.write_text("// over cap\n" * 401, encoding="utf-8")
            subprocess.run(["git", "init", "--quiet"], cwd=root, check=True)
            subprocess.run(["git", "add", "."], cwd=root, check=True)
            environment = dict(os.environ, WORTH_WORKSPACE_ROOT=str(root))
            bash = shutil.which("bash") or "bash"
            if os.name == "nt":
                git_bash = Path(r"C:\Program Files\Git\bin\bash.exe")
                if git_bash.is_file():
                    bash = str(git_bash)
            result = subprocess.run(
                [bash, str(CHECKER), "workspace"], cwd=root, env=environment,
                capture_output=True, text=True, check=False,
            )
            self.assertNotEqual(result.returncode, 0)
            for path in paths:
                self.assertIn(f"FAIL: {path} is 401 lines", result.stdout)


if __name__ == "__main__":
    unittest.main()
