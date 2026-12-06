"""Compare the Lean admission table with the public Rust substrate crate."""
import difflib
import json
from pathlib import Path
import subprocess
import tempfile


HERE = Path(__file__).absolute().parent
ROOT = HERE.parents[2]

with tempfile.TemporaryDirectory(prefix="worth-global-conformance-") as scratch:
    manifest = Path(scratch) / "Cargo.toml"
    rust = json.dumps(str(HERE / "compare.rs"))
    foundation = json.dumps(str(ROOT / "crates/worth-foundational"))
    substrate = json.dumps(str(ROOT / "crates/worth-global-substrate"))
    manifest.write_text(f"""
[package]
name = "global-substrate-conformance"
version = "0.0.0"
edition = "2024"

[[bin]]
name = "global-substrate-conformance"
path = {rust}

[dependencies]
worth-foundational = {{ path = {foundation} }}
worth-global-substrate = {{ path = {substrate} }}
""", encoding="utf-8")
    model = subprocess.check_output(
        ["lean", "--run", str(HERE / "GlobalRelationalWorld.lean")], text=True,
    ).splitlines(keepends=True)
    actual = subprocess.check_output(
        ["cargo", "run", "--quiet", "--manifest-path", str(manifest)], cwd=ROOT, text=True,
    ).splitlines(keepends=True)
    if model != actual:
        raise SystemExit("".join(difflib.unified_diff(model, actual, "Lean", "Rust")))
    if len(actual) != 12:
        raise SystemExit("incomplete substrate admission cases")
    print(f"Global substrate admission conformance passed ({len(actual)} cases)")
