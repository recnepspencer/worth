"""Fixtures for the selftest: `cases/<rule module>.py` holds `CASES` for the
rule of the same file name, so a new rule lands with its fixtures in one
new file pair."""
from __future__ import annotations

from dataclasses import dataclass, field

APP_CARGO = """[package]
name = "app"
version = "0.1.0"
edition = "2024"

[dependencies]
worth-query-host = "0.1"
worth-query-decl = "0.1"
"""


@dataclass
class Case:
    name: str
    files: dict[str, str]
    errors: int = 0
    advisories: int = 0
    manifest: dict = field(default_factory=dict)

    @property
    def positive(self) -> bool:
        return bool(self.errors or self.advisories)

    def tree(self) -> dict[str, str]:
        return {"Cargo.toml": APP_CARGO, **self.files}
