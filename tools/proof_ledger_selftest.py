"""Self-test of the proof-ledger guard, run by `tools/proof_scope.py --selftest`.

1. `--check` passes on the tree, then exits 1 naming the proof and the broken
   citation when, in memory, a cited Rust file is deleted, a cited item is
   renamed, or a ledger title is dropped; when a conformance witness is
   deleted, replaced by an unrelated test, stripped of `#[test]`, left only
   in a macro's arguments or unmounted, by its parent module or by the
   package's `Cargo.toml`; and when a ledger stops naming it. It still passes
   when the witness is mounted another way.
2. Each wording the guard binds (`tools/proof_ledger.py`, rules 2 to 5) is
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

MEMO = "crates/worth-query-host/src/memo/answers/asking.rs"
MEMO_READS = "crates/worth-query-host/src/memo/answers/dependencies.rs"
DISCLOSURE = "proofs/lean/HostSoundness/ReadingDisclosure.lean"
FRONTIER = "crates/worth-query-open/tests/suite/footprint_memo/frontier.rs"
FOOTPRINT_MEMO = "crates/worth-query-open/tests/suite/footprint_memo.rs"
OPEN_MANIFEST = "crates/worth-query-open/Cargo.toml"
FORK_WITNESS = "fork_vector_compares_each_branches_own_disclosure"
FORK = "proofs/quint/host/ForkSchedules.qnt"
MEMO_EVIDENCE = "crates/worth-query-host/src/memo/answers/disclosure.rs"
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
WITNESSES = """fn replay_helper() {}
#[test]
#[should_panic(expected = "a [bracketed] cause")]
fn vector_replays() { replay_helper() }
// #[test]
fn commented_out() {}
"""
FILES = {"crates/worth-x/src/home.rs": RUST, "crates/worth-x/src/live/mod.rs": "mod page;\n",
         "crates/worth-x/src/live/page.rs": "pub fn poll_page() {}\n",
         "crates/worth-x/tests/suite.rs": "mod suite {\n    mod replays;\n    mod paged;\n    // mod orphan;\n"
                                          "    #[path = \"../moved/elsewhere.rs\"]\n    mod renamed;\n}\n",
         "crates/worth-x/tests/suite/replays.rs": "mod nested;\n" + WITNESSES,
         "crates/worth-x/tests/suite/replays/nested.rs": WITNESSES,
         "crates/worth-x/tests/suite/paged/mod.rs": "mod reopened;\n",
         "crates/worth-x/tests/suite/paged/reopened.rs": WITNESSES,
         "crates/worth-x/tests/suite/helpers.rs": WITNESSES,
         "crates/worth-x/tests/suite/orphan.rs": WITNESSES,
         "crates/worth-x/tests/moved/elsewhere.rs": WITNESSES}
MANIFESTS = {"crates/worth-x/Cargo.toml": "[package]\n"}
SUITE = "crates/worth-x/tests/suite"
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
    "a mounted witness": f"{SUITE}/replays.rs::vector_replays",
    "a witness in a nested module": f"{SUITE}/replays/nested.rs::vector_replays",
    "a witness under a mod.rs": f"{SUITE}/paged/reopened.rs::vector_replays",
    "a witness mounted by a path attribute": "crates/worth-x/tests/moved/elsewhere.rs::vector_replays",
    "a witness named beside one of its citations": f"{SUITE}/replays.rs replays it (`vector_replays` in {SUITE}/replays.rs)",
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
    "a missing witness file": (f"{SUITE}/gone.rs::vector_replays", f"missing Rust file `{SUITE}/gone.rs`"),
    "a missing witness function": (f"{SUITE}/replays.rs::vector_vanished", "`vector_vanished`"),
    "an unmounted witness module": (f"{SUITE}/helpers.rs::vector_replays", "which no test target mounts"),
    "a witness module only a comment mounts": (f"{SUITE}/orphan.rs::vector_replays", "which no test target mounts"),
    "a helper named as a witness": (f"{SUITE}/replays.rs::replay_helper", "not a `#[test]` function"),
    "a commented-out test attribute": (f"{SUITE}/replays.rs::commented_out", "not a `#[test]` function"),
    "a test file cited without its witness": (f"replayed by {SUITE}/replays.rs", "without naming a `#[test]`"),
    "a mod.rs cited for its child's witness": (f"{SUITE}/paged/mod.rs::vector_replays", "`vector_replays`"),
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
    """The drift of a one-line ledger whose other citations hold."""
    text = (f"// {proof_ledger.TITLE}\n// Modeled: {HOME}.\n"
            f"// Rust witnesses: {SUITE}/replays/nested.rs::vector_replays\n// {wording}\n"
            "module M {\n  val twin_worlds_agree = true\n}\n")
    return proof_ledger.ledger_drift({"proofs/quint/M.qnt": text}, proof_ledger.Tree(FILES, MANIFESTS), [])


def check(proofs: dict[str, str], files: dict[str, str], manifests: dict[str, str]) -> tuple[int, str]:
    """The exit code and stderr of `proof_scope.py --check` over these proofs, this Rust and these manifests."""
    said = io.StringIO()
    with (mock.patch.object(proof_scope, "proof_texts", lambda: proofs), contextlib.redirect_stderr(said),
          mock.patch.object(proof_ledger.Tree, "read", lambda root: proof_ledger.Tree(files, manifests))):
        return proof_scope.main(["proof_scope.py", "--check"]), said.getvalue()


def run() -> int:
    survivors = 0

    def expect(verdict: str, label: str, ok: bool, got: object) -> None:
        nonlocal survivors
        survivors += not ok
        print(f"{verdict if ok else 'SURVIVED'} {label}" + ("" if ok else f"\n    got: {got!r}"[:900]))

    proofs, tree = proof_scope.proof_texts(), proof_ledger.Tree.read(proof_scope.ROOT)
    files, manifests = tree.files, tree.manifests
    code, said = check(proofs, files, manifests)
    expect("PASS", "--check holds on the tree", code == 0, said)
    witness = files[FRONTIER].index(f"#[test]\nfn {FORK_WITNESS}(")

    def edited(path: str, text: str) -> dict[str, str]:
        assert text != files[path], f"the plant leaves {path} as it was"
        return {**files, path: text}

    def mounting(declaration: str) -> dict[str, str]:
        return edited(FOOTPRINT_MEMO, files[FOOTPRINT_MEMO].replace("mod frontier;", declaration))

    def manifest(setting: str, target: str = "") -> dict[str, str]:
        text = manifests[OPEN_MANIFEST].replace("[package]\n", f"[package]\n{setting}\n", 1)
        assert text != manifests[OPEN_MANIFEST], f"the plant leaves {OPEN_MANIFEST} as it was"
        return {**manifests, OPEN_MANIFEST: f"{text}\n{target}"}

    nested = f'[[test]]\nname = "frontier"\npath = "{FRONTIER.removeprefix("crates/worth-query-open/")}"\n'
    replacement = FRONTIER.replace("frontier.rs", "replacement.rs")
    unmounted = [DISCLOSURE, FRONTIER, "which no test target mounts"]
    alternatives = {
        "--check with unix and test gates":
            (mounting("#[cfg(unix)] #[cfg(test)] mod frontier;"), manifests),
        "--check with the witness file declared as a nested `[[test]]` target":
            (mounting(""), manifest("", nested)),
        "--check with a commented-out `#[path]` above the witness module":
            (mounting('#[allow(dead_code)]\n// #[path = "footprint_memo/replacement.rs"]\nmod frontier;'), manifests),
    }
    for label, (rust, cargo) in alternatives.items():
        code, said = check(proofs, rust, cargo)
        expect("PASS", label, code == 0, said)
    for source in ("live_footprint", "composition/stopped_attempt"):
        selected, _, _ = proof_scope.select([f"proofs/lean/{source}/lakefile.toml"])
        expect("PASS", f"select shown_snapshot after changing {source}",
               "composition/shown_snapshot" in selected, selected)
    for path in ("crates/worth-relational/src/approval.rs",
                 "crates/worth-query-host/src/write/run.rs",
                 "crates/worth-query-open/tests/suite/actions_and_producers.rs"):
        selected, _, _ = proof_scope.select([path])
        expect("PASS", f"select SsoSoundness after changing {path}",
               "SsoSoundness" in selected, selected)
    renamed = files.copy()
    for path in ("crates/worth-query-host/src/memo/answers/engine.rs", MEMO_EVIDENCE):
        renamed[path] = re.sub(r"\bkey(?=\()", "renamed_key", files[path])
    plants = {
        f"--check after deleting `{MEMO}`":
            (proofs, {path: text for path, text in files.items() if path != MEMO},
             [SYSTEM, f"missing Rust file `{MEMO}`"]),
        f"--check after renaming `compare` in `{MEMO_READS}`":
            (proofs, edited(MEMO_READS, re.sub(r"\bcompare\b", "renamed_compare", files[MEMO_READS])),
             [SYSTEM, "`compare`", MEMO_READS]),
        f"--check after renaming `MemoDisclosure::key` in `{MEMO_EVIDENCE}` and its caller":
            (proofs, renamed, [SYSTEM, "`MemoDisclosure::key`", MEMO_EVIDENCE]),
        f"--check after dropping the ledger title of `{SYSTEM}`":
            ({**proofs, SYSTEM: proofs[SYSTEM].replace(proof_ledger.TITLE, "Notes")}, files,
             [f"`{SYSTEM}` has no `{proof_ledger.TITLE}` ledger"]),
        f"--check after replacing `{FORK_WITNESS}` with an unrelated empty test":
            (proofs, edited(FRONTIER, files[FRONTIER][:witness] + "#[test]\nfn unrelated() {}\n"),
             [DISCLOSURE, f"`{FORK_WITNESS}`", FRONTIER]),
        f"--check after dropping `#[test]` from `{FORK_WITNESS}`":
            (proofs, edited(FRONTIER, files[FRONTIER][:witness] + files[FRONTIER][witness:].removeprefix("#[test]\n")),
             [DISCLOSURE, f"`{FORK_WITNESS}`", "not a `#[test]` function"]),
        f"--check after unmounting `{FRONTIER}`":
            (proofs, mounting(""), unmounted),
        "--check after a raw-string `#[path]` moves the witness module elsewhere":
            (proofs, {**mounting('#[path = r"footprint_memo/replacement.rs"] mod frontier;'), replacement: ""}, unmounted),
        "--check after a `#[path]` that is no string literal":
            (proofs, mounting('#[path = concat!("footprint_memo/", "replacement.rs")] mod frontier;'), unmounted),
        f"--check after `{FORK_WITNESS}` survives only as macro arguments":
            (proofs, edited(FRONTIER, files[FRONTIER][:witness]
                            + f"const _: &str = stringify!(#[test] fn {FORK_WITNESS}() {{}});\n"),
             [DISCLOSURE, f"`{FORK_WITNESS}`", "not a `#[test]` function"]),
        f"--check after the ledger names an unrelated function for `{FORK_WITNESS}`":
            ({**proofs, DISCLOSURE: proofs[DISCLOSURE].replace(f"::{FORK_WITNESS}", "::unrelated")}, files,
             [DISCLOSURE, "`unrelated`", FRONTIER]),
    }
    inactive = [DISCLOSURE, FRONTIER, f"`{FORK_WITNESS}`"]
    source = files[FRONTIER]
    opening = source.index("{", witness)
    closing = proof_ledger.matching(proof_ledger.sanitize(source), opening)
    for body in ("", " /* nothing */ // empty\n"):
        plants[f"--check with empty witness body {body!r}"] = (
            proofs, edited(FRONTIER, source[:opening + 1] + body + source[closing:]), inactive)
    for attr in ("#[ignore]", '#[ignore = "slow"]', "#[cfg(any())]", "#[cfg(all(false, test))]",
                 '#[cfg(feature = "optional")]'):
        plants[f"--check with {attr} on a witness"] = (
            proofs, edited(FRONTIER, source[:witness] + attr + "\n" + source[witness:]), inactive)
    plants["--check with a disabled witness module"] = (proofs, mounting("#[cfg(any())] mod frontier;"), unmounted)
    plants["--check with a disabled inline module"] = (
        proofs, edited(FRONTIER, "#[cfg(any())] mod off {\n" + source + "\n}"), inactive)
    for path in (FORK, DISCLOSURE):
        stripped = re.sub(r"(?m)^(?:// )?Rust witnesses:\n(?:(?://)? +.*?/tests/.*\n)+", "", proofs[path])
        assert stripped != proofs[path]
        plants[f"--check after stripping witnesses from {path}"] = (
            {**proofs, path: stripped}, files, [path, "requires a Rust witness"])
    release = "crates/worth-authz/tests/suite/witness_release_vectors.rs"
    # Both suites replay the same vector. Leave its name only in comments in both.
    without_vector = files.copy()
    for path in (FRONTIER, release):
        assert '"forkVector"' in files[path]
        without_vector[path] = files[path].replace('"forkVector"', '/* "forkVector" */ "other"')
    plants["--check with the vector only in comments"] = (
        proofs, without_vector, [DISCLOSURE, "forkVector", "reader"])
    trace = "crates/worth-query-open/tests/suite/host_quint_trace/fork_schedules.rs"
    plants["--check with a different trace"] = (
        proofs,
        edited(trace, files[trace].replace("fork_schedules.itf.json", "different.itf.json")),
        [FORK, "fork_schedules.itf.json", "reader"])
    plants["--check after removing the model trace name"] = (
        {**proofs, FORK: proofs[FORK].replace("fork_schedules.itf.json", "")}, files,
        ["fork_schedules.itf.json", "no Quint model"])
    replica = "crates/worth-net/tests/suite/replica.rs"
    host_trace = "proofs/quint/host/replica.itf.json"
    plants["--check when both replica readers use the store trace"] = (
        proofs, edited(replica, files[replica].replace(host_trace, "proofs/quint/store/replica.itf.json")),
        ["ReplicaRead.qnt", host_trace, "reader"])
    unbuilt = {
        "--check after `autotests = false` leaves the witness without a target": manifest("autotests = false"),
        "--check after the witness's target sets `harness = false`":
            manifest("", '[[test]]\nname = "suite"\nharness = false\n'),
    }
    cases = [(label, *plant, manifests) for label, plant in plants.items()]
    cases += [(label, proofs, files, unmounted, cargo) for label, cargo in unbuilt.items()]
    for label, texts, rust, named, cargo in cases:
        code, said = check(texts, rust, cargo)
        expect("KILLED", label, code == 1 and any(all(n in line for n in named) for line in said.splitlines()), said)
    for label, wording in HOLDS.items():
        expect("PASS", label, not (found := synthetic(wording)), found)
    for label, (wording, named) in DRIFTS.items():
        found = synthetic(wording)
        expect("KILLED", label, len(found) >= 1 and all("proofs/quint/M.qnt:4" in f for f in found)
               and any(named in f for f in found), found)
    print(f"survivors: {survivors}")
    return 1 if survivors else 0
