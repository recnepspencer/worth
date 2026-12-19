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
    ratchets: dict[tuple[str, str], Ratchet] = field(default_factory=dict)

    def in_composition_root(self, path: str) -> bool:
        root = self.composition_root
        return root is not None and (path == root or path.startswith(root.rstrip("/") + "/"))


def parse(data: object, rules: set[str], root: pathlib.Path) -> Policy:
    if not isinstance(data, dict):
        raise PolicyError("the manifest is not a JSON object")
    unknown = set(data) - {*PATH_KEYS, "ratchets"}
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
    for entry in data.get("ratchets", []):
        if not isinstance(entry, dict) or set(entry) != RATCHET_KEYS:
            raise PolicyError(f"a ratchet has exactly the keys {sorted(RATCHET_KEYS)}: {entry!r}")
        path = entry["path"]
        if not isinstance(path, str) or not path:
            raise PolicyError(f"a ratchet names no path: {entry!r}")
        ratchet = Ratchet(entry["rule"], pathlib.PurePosixPath(path).as_posix(), entry["count"], entry["reason"])
        if ratchet.rule not in rules:
            raise PolicyError(f"ratchet names unknown rule {ratchet.rule!r} (rules: {sorted(rules)})")
        if type(ratchet.count) is not int or ratchet.count < 1:
            raise PolicyError(f"ratchet {ratchet.rule} {ratchet.path} needs a positive integer count")
        if not isinstance(ratchet.reason, str) or not ratchet.reason.strip():
            raise PolicyError(f"ratchet {ratchet.rule} {ratchet.path} needs a reason")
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
