"""Self-test of the proof-ledger guard, run by `tools/proof_scope.py --selftest`.

1. `--check` passes on the tree, then exits 1 naming the proof and the broken
   citation when, in memory, a cited Rust file is deleted, a cited item is
   renamed, or a ledger title is dropped.
2. Each wording the guard binds (`tools/proof_ledger.py`, rules 2 to 4) is
   reported when its target is gone, and each wording of plain prose is not.

Prints PASS/KILLED lines and `survivors: N`.
"""
from __future__ import annotations

import contextlib
import io
import re
from unittest import mock

import proof_ledger
import proof_scope

MEMO = "crates/worth-query-host/src/read/memo/mod.rs"
MEMO_EVIDENCE = "crates/worth-query-host/src/read/memo/evidence.rs"
SYSTEM = "proofs/quint/WholeSystemLifecycle.qnt"
RUST = """//! Deleted `gone_item` lingers in this comment.
pub(crate) struct Home { head: u64, rows: Arc<[u64]> }
impl Home {
    pub const fn undo(&self) -> u64 { self.drive(self.head) }
}
pub enum Phase { Open, Closed(u64) }
pub trait Driver { fn dispatch(&self); }
fn admit_tx() { let text = "gone_item"; ledger_row(text) }
"""
FILES = {"crates/worth-x/src/home.rs": RUST, "crates/worth-x/src/live/mod.rs": "mod page;\n",
         "crates/worth-x/src/live/page.rs": "pub fn poll_page() {}\n"}
HOME = "crates/worth-x/src/home.rs"
HOLDS = {
    "a list in parentheses": f"{HOME} (`Home::undo`, `admit_tx`)",
    "a list after a colon": f"{HOME}: Home::undo, admit_tx (the door)",
    "a scoped path": f"{HOME}::admit_tx",
    "a field, a variant and a trait method": f"{HOME}: Home::head, Phase::Closed, Driver::dispatch",
    "an item in a file": f"`Home::undo` and `admit_tx` in {HOME}",
    "a used item": f"`ledger_row` ({HOME})",
    "a wrapped comment": f"`Home::undo`\n// ({HOME}) keeps it",
    "a line range": f"{HOME}:2-5",
    "a submodule of mod.rs": "crates/worth-x/src/live/mod.rs (`poll_page`)",
    "a cited directory": "crates/worth-x/src/live",
    "an explanation after a colon": f"{HOME}: the writer admits each change, in order",
    "prose after a sentence": f"the door lives in {HOME}. Undo is whole, never partial.",
    "standard types": "shares by `Arc::make_mut` up to i64::MAX",
    "a name the model defines": "`twin_worlds_agree` states it",
}
DRIFTS = {
    "a missing file": ("crates/worth-x/src/gone.rs", "missing Rust file `crates/worth-x/src/gone.rs`"),
    "a shorthand path": ("live/page.rs", "`live/page.rs`, which is not an explicit path"),
    "a brace list": ("crates/worth-x/src/{home,gone}.rs", "not an explicit path"),
    "a line past the end": (f"{HOME}:400", "past its end"),
    "a missing directory": ("crates/worth-x/src/gone", "missing directory `crates/worth-x/src/gone`"),
    "an item only a comment or string names": (f"{HOME} (`gone_item`)", "`gone_item`"),
    "a listed item": (f"{HOME}: Home::undo, Home::redo", "`Home::redo`"),
    "a scoped item": (f"{HOME}::redo_tx", "`redo_tx`"),
    "a method of another type": (f"{HOME} (`Phase::undo`)", "`Phase::undo`"),
    "an item in a file": (f"`Home::undo` and `Home::redo` in {HOME}", "`Home::redo`"),
    "an item beside a file": (f"`redo_tx` ({HOME})", "`redo_tx`"),
    "an item of a submodule": ("crates/worth-x/src/live/mod.rs (`gone_page`)", "`gone_page`"),
    "a method beside no path": ("Home::redo moves the head", "`Home::redo`"),
    "a deleted type": ("the pace is `Pacer::moved`", "`Pacer::moved`"),
    "a deleted function": ("as `redo_tx` reads it", "`redo_tx`"),
}


def synthetic(wording: str) -> list[str]:
    """The drift of a one-line ledger whose only other citation holds."""
    text = (f"// {proof_ledger.TITLE}\n// Modeled: {HOME}.\n//\n// {wording}\n"
            "module M {\n  val twin_worlds_agree = true\n}\n")
    return proof_ledger.ledger_drift({"proofs/quint/M.qnt": text}, proof_ledger.Tree(FILES))


def check(proofs: dict[str, str], files: dict[str, str]) -> tuple[int, str]:
    """The exit code and stderr of `proof_scope.py --check` over these proofs and this Rust."""
    said = io.StringIO()
    with (mock.patch.object(proof_scope, "proof_texts", lambda: proofs), contextlib.redirect_stderr(said),
          mock.patch.object(proof_ledger.Tree, "read", lambda root: proof_ledger.Tree(files))):
        return proof_scope.main(["proof_scope.py", "--check"]), said.getvalue()


def run() -> int:
    survivors = 0

    def expect(verdict: str, label: str, ok: bool, got: object) -> None:
        nonlocal survivors
        survivors += not ok
        print(f"{verdict if ok else 'SURVIVED'} {label}" + ("" if ok else f"\n    got: {got!r}"[:900]))

    proofs, files = proof_scope.proof_texts(), proof_ledger.Tree.read(proof_scope.ROOT).files
    code, said = check(proofs, files)
    expect("PASS", "--check holds on the tree", code == 0, said)
    for source in ("live_footprint", "composition/stopped_attempt"):
        selected, _, _ = proof_scope.select([f"proofs/lean/{source}/lakefile.toml"])
        expect("PASS", f"select shown_snapshot after changing {source}",
               "composition/shown_snapshot" in selected, selected)
    # A mod.rs citation covers both the call and the submodule declaration.
    renamed = files.copy()
    for path in (MEMO, MEMO_EVIDENCE):
        renamed[path] = re.sub(r"\bkey(?=\()", "renamed_key", files[path])
    plants = {
        f"--check after deleting `{MEMO}`":
            (proofs, {path: text for path, text in files.items() if path != MEMO},
             [SYSTEM, f"missing Rust file `{MEMO}`"]),
        f"--check after renaming `MemoDisclosure::key` in `{MEMO_EVIDENCE}` and its caller":
            (proofs, renamed, [SYSTEM, "`MemoDisclosure::key`", MEMO]),
        f"--check after dropping the ledger title of `{SYSTEM}`":
            ({**proofs, SYSTEM: proofs[SYSTEM].replace(proof_ledger.TITLE, "Notes")}, files,
             [f"`{SYSTEM}` has no `{proof_ledger.TITLE}` ledger"]),
    }
    for label, (texts, rust, named) in plants.items():
        code, said = check(texts, rust)
        expect("KILLED", label, code == 1 and any(all(n in line for n in named) for line in said.splitlines()), said)
    for label, wording in HOLDS.items():
        expect("PASS", label, not (found := synthetic(wording)), found)
    for label, (wording, named) in DRIFTS.items():
        found = synthetic(wording)
        expect("KILLED", label, len(found) >= 1 and all("proofs/quint/M.qnt:4" in f for f in found)
               and any(named in f for f in found), found)
    print(f"survivors: {survivors}")
    return 1 if survivors else 0
