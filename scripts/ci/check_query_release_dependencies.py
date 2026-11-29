"""Ensure simulation and court features stay out of shipping Cargo trees."""

from pathlib import Path
import re
import subprocess


ROOT = Path(__file__).resolve().parents[2]
SHIPPING_ROOTS = {
    "workspaces/worth-query/Cargo.toml": ("worth-query-host", "worth-query-decl"),
    "workspaces/worth-query-bank-world/Cargo.toml": ("bank-server",),
}
FORBIDDEN = re.compile(r'^worth-dst v|\bfeature "court-doors"|[\[, ]court-doors(?=[,\]])')


def main():
    failed = False
    for manifest, packages in SHIPPING_ROOTS.items():
        for package in packages:
            # Feature edges and the resolved feature list both matter. Cargo
            # can omit a feature edge after deduplicating its target.
            result = subprocess.run(
                ["cargo", "tree", "--locked", "--manifest-path", manifest, "-p", package,
                 "-e", "normal,features", "--target", "all", "--prefix", "none", "-f", "{p} [{f}]"],
                cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True, encoding="utf-8",
            )
            violations = sorted({line for line in result.stdout.splitlines() if FORBIDDEN.search(line)})
            if violations:
                failed = True
                for line in violations:
                    print(f"FAIL: {package} ships {line}")
            else:
                print(f"PASS: {package} shipping graph excludes worth-dst and court-doors")
    return int(failed)


if __name__ == "__main__":
    raise SystemExit(main())
