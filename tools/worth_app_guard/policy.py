"""The app's guard manifest (`--manifest <json>`): what it declares lawful.

    {
      "scopes_module": "src/scopes.rs",      # the one file minting ScopeKey
      "composition_root": "src/app",         # a file or directory
      "clippy_toml": "clippy.toml",          # the workspace Clippy config
      "ratchets": [{"rule": "raw-scope", "path": "src/program.rs",
                    "count": 2, "reason": "Migrated in Phase 6"}]
    }

Every path is relative to the scanned root. A ratchet pins the exact
number of error findings one rule may report in one file; it never
excuses an advisory. Unknown keys and malformed entries refuse the run.
"""
from __future__ import annotations

import json
import pathlib
from dataclasses import dataclass, field

PATH_KEYS = ("scopes_module", "composition_root", "clippy_toml")
RATCHET_KEYS = {"rule", "path", "count", "reason"}


class PolicyError(Exception):
    pass


@dataclass(frozen=True)
class Ratchet:
    rule: str
    path: str
    count: int
    reason: str


@dataclass
class Policy:
    scopes_module: str | None = None
    composition_root: str | None = None
    clippy_toml: str | None = None
    landing_doors: set[str] = field(default_factory=set)
    ratchets: dict[tuple[str, str], Ratchet] = field(default_factory=dict)

    def in_composition_root(self, path: str) -> bool:
        root = self.composition_root
        return root is not None and (path == root or path.startswith(root.rstrip("/") + "/"))


def parse_ratchet(entry: object, rules: set[str]) -> Ratchet:
    if not isinstance(entry, dict) or set(entry) != RATCHET_KEYS:
        raise PolicyError(f"a ratchet has exactly the keys {sorted(RATCHET_KEYS)}: {entry!r}")
    rule, path, count, reason = (entry[k] for k in ("rule", "path", "count", "reason"))
    if not isinstance(rule, str) or rule not in rules:
        raise PolicyError(f"ratchet names unknown rule {rule!r} (rules: {sorted(rules)})")
    if not isinstance(path, str) or not path.strip():
        raise PolicyError(f"ratchet {rule} needs a path, got {path!r}")
    if type(count) is not int or count < 1:
        raise PolicyError(f"ratchet {rule} {path} needs a positive integer count, got {count!r}")
    if not isinstance(reason, str) or not reason.strip():
        raise PolicyError(f"ratchet {rule} {path} needs a reason, got {reason!r}")
    return Ratchet(rule, pathlib.PurePosixPath(path).as_posix(), count, reason)


def parse(data: object, rules: set[str], root: pathlib.Path) -> Policy:
    if not isinstance(data, dict):
        raise PolicyError("the manifest is not a JSON object")
    unknown = set(data) - {*PATH_KEYS, "ratchets", "landing_doors"}
    if unknown:
        raise PolicyError(f"unknown manifest keys {sorted(unknown)}")
    policy = Policy()
    for key in PATH_KEYS:
        value = data.get(key)
        if value is None:
            continue
        if not isinstance(value, str) or not value or not (root / value).exists():
            raise PolicyError(f"`{key}` must name an existing path under the root, got {value!r}")
        setattr(policy, key, pathlib.PurePosixPath(value).as_posix())
    doors = data.get("landing_doors", [])
    if not isinstance(doors, list):
        raise PolicyError("landing_doors must be a list of Rust files")
    for door in doors:
        if not isinstance(door, str):
            raise PolicyError("landing_doors must name Rust files")
        path = pathlib.PurePosixPath(door)
        if (path.is_absolute() or ".." in path.parts or path.suffix != ".rs"
                or not (root / path).is_file() or not (root / path).resolve().is_relative_to(root.resolve())):
            raise PolicyError(f"invalid landing door {door!r}")
        policy.landing_doors.add(path.as_posix())
    ratchets = data.get("ratchets", [])
    if not isinstance(ratchets, list):
        raise PolicyError(f"`ratchets` must be a list, got {ratchets!r}")
    for entry in ratchets:
        ratchet = parse_ratchet(entry, rules)
        if (ratchet.rule, ratchet.path) in policy.ratchets:
            raise PolicyError(f"duplicate ratchet {ratchet.rule} {ratchet.path}")
        policy.ratchets[(ratchet.rule, ratchet.path)] = ratchet
    return policy


def load(path: pathlib.Path, rules: set[str], root: pathlib.Path) -> Policy:
    try:
        data = json.loads(path.read_text())
    except (OSError, json.JSONDecodeError) as e:
        raise PolicyError(f"cannot read manifest {path}: {e}") from e
    return parse(data, rules, root)
