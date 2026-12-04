"""Compare the kernel-checked layout model with the compiled Rust owner."""
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[2] / "tools/lean"))
from run_lean import find_tool

with tempfile.TemporaryDirectory() as scratch:
    binary = Path(scratch) / "compare_layouts"
    subprocess.run(
        ["rustc", "--edition=2024", "-A", "dead_code", str(HERE / "compare.rs"), "-o", str(binary)],
        check=True,
    )
    word = subprocess.check_output([binary], text=True).strip()
    cases = subprocess.check_output(
        [find_tool("lean"), "--run", HERE / "RetainedAllocationLayout.lean", word],
        text=True,
    )
    if len(cases.splitlines()) != 18:
        raise SystemExit("incomplete allocation layout cases")
    subprocess.run([binary, "--compare"], input=cases, text=True, check=True)
    print(f"Allocation layout conformance passed ({len(cases.splitlines())} cases)")
