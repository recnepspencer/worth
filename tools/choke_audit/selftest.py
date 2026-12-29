#!/usr/bin/env python3
"""Self-test of tools/choke_audit: every rule passes clean code and kills a mutant.

Usage: python3 -B tools/choke_audit/selftest.py

1. Lexer and extractor edge cases (comments, raw and byte strings, chars
   versus lifetimes, `cfg(test)`, visibility, owners, calls and arguments).
2. Synthetic clean/mutant pairs for every `--check` match kind and seal,
   and for every `--discover` analysis (selftest_cases.py).
3. Live plants: the real manifest over the real tree reports nothing, then
   one violation per real confinement rule, planted in memory into a real
   file, must be reported under that rule's id, and every real seal must
   fire once its item is widened to `pub`.

Prints PASS/KILLED lines and `survivors: N`; exits 1 when any case fails.
"""

from __future__ import annotations

import copy
import pathlib
import sys

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import check  # noqa: E402
import selftest_cases  # noqa: E402
from lexer import LexError, tokenize  # noqa: E402
from rust_ast import flatten_use, parse  # noqa: E402
from workspace import Unit, Workspace, load  # noqa: E402

ROOT = HERE.parents[1]


class Report:
    def __init__(self):
        self.fails = 0

    def expect(self, label, ok, detail=None):
        self.fails += not ok
        print(("PASS " if ok else "FAIL ") + label + ("" if ok else f"\n    got: {detail!r}"[:600]))

    def pair(self, label, clean, mutant):
        """`clean` findings must be empty and `mutant` findings must not."""
        held, killed = not clean, bool(mutant)
        self.fails += not (held and killed)
        print(("KILLED " if held and killed else "SURVIVED ") + label
              + ("" if held else f"\n    clean flagged: {clean!r}"[:600])
              + ("" if killed else "\n    mutant not reported"))


LEXER_SRC = r'''// rel.view( in a line comment
/* outer /* nested rel.view( */ still comment */
const R: &str = r#"raw "quoted" rel.view("#;
const B: &[u8] = b"bytes\" rel.view(";
const C: char = '\'';
const D: u8 = b'\x7f';
fn life<'a>(x: &'a str) -> &'a str { 'outer: loop { break 'outer; } x }
const M: &str = "multi
line";
fn r#type() {}
'''


def lexer_cases(report: Report) -> None:
    toks = tokenize(LEXER_SRC)
    texts = [t[1] for t in toks]
    report.expect("lexer drops line, nested block and doc comments", "view" not in texts, texts)
    report.expect("lexer keeps raw strings whole", 'r#"raw "quoted" rel.view("#' in texts, texts)
    report.expect("lexer keeps byte strings with escapes whole", 'b"bytes\\" rel.view("' in texts, texts)
    report.expect("lexer reads an escaped quote char", ("chr", "'\\''") in [(k, t) for k, t, _ in toks], texts)
    report.expect("lexer reads a byte char", "b'\\x7f'" in texts, texts)
    report.expect("lexer tells lifetimes and labels from chars",
                  [t for k, t, _ in toks if k == "lt"] == ["'a", "'a", "'a", "'outer", "'outer"], toks)
    report.expect("lexer counts lines through a multi-line string",
                  next(line for k, t, line in toks if t == "fn" and line > 7) == 10, toks)
    report.expect("lexer reads a raw identifier", ("id", "type") in [(k, t) for k, t, _ in toks], texts)
    sources = [AST_SRC, LEXER_SRC] + [text for case in selftest_cases.CHECK_CASES
                                       for files in case[2:] for text in files.values()]
    crashed = []
    for src in sources:
        texts = [t[1] for t in tokenize(src)]
        for n in range(len(texts) + 1):
            try:
                parse(" ".join(texts[:n]))
            except Exception as error:  # noqa: BLE001 - any crash is the failure
                crashed.append((" ".join(texts[:n])[-60:], repr(error)))
                break
    report.expect("extractor survives every truncated prefix of the fixtures", not crashed, crashed)
    report.expect("extractor reads an attribute-only file", parse("#![allow(dead_code)]\n").fns == [])
    try:
        tokenize("/* never closed")
        report.expect("lexer refuses an unterminated block comment", False)
    except LexError:
        report.expect("lexer refuses an unterminated block comment", True)


AST_SRC = '''use crate::{a::{self, b as c}, d::*};
pub(crate) struct Fused { inner: Arc<dyn Media>, pub(super) health: Health }
pub enum Field { Value(Value), Withheld }
impl<T: Clone> Media for Fused<T> {
    fn sync(&self, name: &str) -> Result<(), E> {
        self.inner.sync(name, 0, None, &[])?;
        Store::open::<u8>(true, false);
        Ok(())
    }
}
impl Core {
    pub(in crate::home) fn open_view(&self) -> bool {
        true
    }
}
pub(crate) mod inner {
    pub fn deep() -> Result<bool, E> { Ok(false) }
}
#[cfg(test)]
mod tests { fn hidden() {} }
trait Seam { fn op(&self); }
'''


def ast_cases(report: Report) -> None:
    src = parse(AST_SRC, ("home",))
    fns = {f.qual: f for f in src.fns}
    report.expect("extractor drops cfg(test) items", "hidden" not in fns and bool(src.skipped), list(fns))
    sync = fns.get("Fused::sync")
    report.expect("extractor finds trait impl owner, trait and exact lines",
                  sync is not None and (sync.trait, sync.line, sync.end_line, sync.is_method) == ("Media", 5, 9, True),
                  sync)
    calls = {c.name: c for c in sync.calls} if sync else {}
    inner = calls.get("sync")
    report.expect("extractor records a method call's receiver and argument tokens",
                  inner is not None and inner.receiver == "inner"
                  and inner.args == [("name",), ("0",), ("None",), ("&", "[", "]")], inner)
    opened = calls.get("open")
    report.expect("extractor records a turbofish path call",
                  opened is not None and opened.path == ("Store", "open") and len(opened.args) == 2, opened)
    view = fns.get("Core::open_view")
    report.expect("extractor reads restricted visibility and constant stubs",
                  view is not None and view.vis == "pub(in crate::home)" and view.stub == "true", view)
    deep = fns.get("deep")
    report.expect("extractor nests inline modules", deep is not None and deep.module == ("home", "inner")
                  and deep.stub == "Ok(false)", deep)
    report.expect("extractor gives trait declarations the trait's visibility",
                  fns.get("Seam::op") is not None and fns["Seam::op"].vis == "private", fns.get("Seam::op"))
    fused = next((t for t in src.types if t.name == "Fused"), None)
    report.expect("extractor reads struct fields with visibility",
                  fused is not None and [(n, v) for n, v, _ in fused.fields]
                  == [("inner", "private"), ("health", "pub(super)")], fused)
    field = next((t for t in src.types if t.name == "Field"), None)
    report.expect("extractor reads enum variants", field is not None
                  and [n for n, _, _ in field.fields] == ["Value", "Withheld"], field)
    report.expect("extractor flattens grouped, renamed and glob imports",
                  [u.path for u in src.uses] == [("crate", "a"), ("crate", "a", "b"), ("crate", "d", "*")],
                  [u.path for u in src.uses])
    report.expect("flatten_use keeps nested groups",
                  flatten_use("x :: { y :: { z , w } , v }".split()) == [("x", "y", "z"), ("x", "y", "w"), ("x", "v")])


# One real file and one planted line per real confinement rule. The plant
# goes at the end of the file, inside no allowed function.
LIVE_PLANTS = {
    "archive-maintenance": ("crates/worth-home/src/replica.rs", "fn bypass(s: S) { s.cover_held_tail(); }"),
    "retired-export-doors": ("crates/worth-store/src/replica/transfer.rs", "fn bypass(s: S) { s.durable_lsn(); }"),
    "store-wal-progress": ("crates/worth-store/src/archive/range.rs", "fn bypass(s: S) { s.wal.drive(end, need); }"),
    "shown-export-limit": ("crates/worth-home/src/archive.rs", "fn bypass(s: S) { s.covered_range(u64::MAX); }"),
    "store-wal-loan": ("crates/worth-store/src/store.rs", "fn bypass(s: S) { s.wal.loan(1, 2); }"),
    "store-export-frames": ("crates/worth-store/src/archive/mod.rs", "fn bypass(r: R) { r.original_frames(); }"),
    "relational-effect-dispatch": ("crates/worth-home/src/effects.rs",
                                   "fn bypass(d: D) { d.dispatch(send, intent); }"),
    "exec-worker-creation": ("crates/worth-signal/src/lib.rs", "fn bypass() { std::thread::spawn(|| ()); }"),
    "exec-thread-import": ("crates/worth-store/src/store.rs", "use std::thread;"),
    "action-approval-spend": ("crates/worth-query-host/src/write/action.rs",
                              "fn bypass(tx: &mut Tx) { let _ = home.spend_approval(tx, plan, proof, admission); }"),
    "home-fresh-auth-landing": ("crates/worth-relational/src/commit/fresh_auth.rs",
                                "fn bypass(p: &mut Prepared, at: Stamp) { p.take_spends().land(at); }"),
    "http-dispatch-path": ("crates/worth-http/src/lib.rs", "fn bypass(s: S) { s.open_session(caller); }"),
    "net-handshake-handoff": ("crates/worth-net/src/lib.rs", "fn bypass(s: S) { s.dangerous_into_kernel_connection(); }"),
    "authority-wall": ("crates/worth-relational/src/lib.rs", "fn bypass(c: C) { c.wall(); }"),
    "authority-wall-qualified": ("crates/worth-relational/src/lib.rs", "fn bypass(c: C) { Clock::wall(c); }"),
    "net-session-path": ("crates/worth-net/src/lib.rs", "fn bypass(s: S) { s.open_session(key); }"),
    "net-authenticated-dispatch": ("crates/worth-net/src/lib.rs", "fn bypass(h: H) { h.session(p); }"),
    "http-authenticated-dispatch": ("crates/worth-http/src/lib.rs", "fn bypass(h: H) { h.session(p); }"),
    "http-transport-admission": ("crates/worth-http/src/lib.rs", "fn bypass() { ParkedConn::new(p, None, 0); }"),
    "http-no-registration": ("crates/worth-http/src/server.rs", "fn bypass(g: G) { g.register_principal(key); }"),
    "store-raw-media-mutation": ("crates/worth-store/src/store.rs", 'fn bypass(s: &S) { let _ = s.inner.remove("x"); }'),
    "store-fuse-at-birth": ("crates/worth-store/src/store.rs", "fn bypass(m: M) { let _ = FusedMedia::new(m); }"),
    "store-snapshot-at-birth": ("crates/worth-store/src/store/snapshot.rs",
                                "fn bypass(d: &SnapshotDirectory) { let _ = FusedMedia::snapshot(d.0.clone()); }"),
    "store-subsystem-media-handles": ("crates/worth-store/src/blob/writer.rs",
                                      "fn bypass() { let _ = BlobStore::scan(a, b, c, d, e); }"),
    "store-os-files": ("crates/worth-store/src/wal/segments.rs", 'fn bypass() { let _ = std::fs::remove_file("x"); }'),
    "store-os-file-writes": ("crates/worth-store/src/pages/node_store.rs", 'fn bypass(f: &mut F) { f.write_all(b"x"); }'),
    "media-devices": ("crates/worth-relational/src/lib.rs", "struct Shadow;\nimpl worth_store::Media for Shadow {}"),
    "sha2-derivation-owner": ("crates/worth-merge/src/plan.rs",
                              'fn bypass() -> [u8; 32] { sha2::Sha256::digest(b"x").into() }'),
    "host-batch-disclosure": ("crates/worth-query-host/src/query/mod.rs",
                              "fn bypass(v: &ReadView) { let _ = v.fields_many(ids, aspects); }"),
    "host-probe-disclosure": ("crates/worth-query-host/src/query/mod.rs",
                              "fn bypass(v: &ReadView) { let _ = v.probe_fields(key, probe, aspects); }"),
    "host-history-movements": ("crates/worth-query-host/src/session/undo.rs",
                               "fn bypass(c: &Core) { let _ = c.rel.redo(from, to, by); }"),
    "host-qualified-history-movements": ("crates/worth-query-host/src/session/undo.rs",
                                         "fn bypass(c: &Core) { let _ = Home::undo_keeping(&c.rel, from, by); }"),
    "host-spine-read-door": ("crates/worth-query-host/src/home/fenced.rs",
                             "impl Core { fn sneak(&self) { let _ = self.rel.posture(b, r); } }"),
    "host-field-history": ("crates/worth-query-host/src/read/access.rs",
                           "fn bypass(v: &ReadView) { v.why_changed(e, a, 1); }"),
    "host-qualified-field-history": ("crates/worth-query-host/src/read/access.rs",
                                     "fn bypass(v: &ReadView) { ReadView::diff_from(v, v); }"),
    "host-spine-write-doors": ("crates/worth-query-host/src/session/secrets.rs",
                               "fn bypass(c: &Core) { let _ = c.rel.begin(MAIN, Some(p)); }"),
    "store-full-sync-gate": ("crates/worth-store/src/wal/group_commit.rs",
                             'fn bypass(m: &dyn Media) { let _ = m.sync("x", SyncStrength::Full); }'),
    "authz-disclosed-field-construction": ("crates/worth-devtools/src/field.rs",
                                           "fn bypass() -> DisclosedField { DisclosedField::Withheld }"),
    "effect-ledger-codec": ("crates/worth-query-host/src/lib.rs", "pub use worth_relational::decode_effect;"),
    "home-effect-transitions": ("crates/worth-query-host/src/lib.rs", "pub use worth_relational::revise_effect;"),
    "home-engine-open": ("crates/worth-query-host/src/lib.rs", "fn bypass() { let _ = Tx::new; }"),
    "home-engine-access": ("crates/worth-query-host/src/lib.rs", "fn bypass(tx: &mut Tx) { tx.edit_draft(); }"),
    "home-seal-tx": ("crates/worth-query-host/src/lib.rs", "fn bypass() { let _ = Prepared::seal_tx; }"),
    "home-admit-on-root": ("crates/worth-home/src/effects.rs", "fn bypass() { prepared.admit_on_root(root, None); }"),
    "relational-commit-pipeline": ("crates/worth-home/src/effects.rs",
                                   "fn bypass(tx: Tx) { let _ = seal(tx, w, b); }"),
    "relational-derived-reads-subject": ("crates/worth-relational/src/derived/naming.rs",
                                         "fn bypass(r: R, s: S, c: &C) { let _ = DerivedReads::new(r, s, OTHER, c); }"),
    "home-release-judge": ("crates/worth-query-host/src/disclose/pinned.rs",
                           "fn sneak(v: &ReadView, r: &Arc<DbRoot>) -> bool { v.still_disclosed(r).is_ok() }"),
    "home-release-door": ("crates/worth-home/src/readiness.rs",
                          "impl Home { fn sneak(&self, v: &[&ReadView]) { let _ = self.release_on(v, None, false, f); } }"),
    "relational-live-footprint-door": ("crates/worth-home/src/live/posture.rs",
                                       "impl Home { fn sneak(&self, n: &WatchFootprint, c: &[C]) { let _ = n.judged(c); } }"),
    "live-cursor-drain": ("crates/worth-query-host/src/live/commits.rs",
                          "fn bypass(c: &mut Changes) { let _ = c.cursor.poll(); }"),
    "live-cursor-drain-qualified": ("crates/worth-query-host/src/live/relayed.rs",
                                    "fn bypass(c: &mut LiveCursor) { let _ = LiveCursor::poll(c); }"),
    "relational-transition-registry-exhaustive": (
        "crates/worth-relational/src/lifecycle/transition.rs",
        "fn undecided(t: Transition) -> bool { match t { Transition::Commit => true, _ => false } }"),
    "relational-manual-merge-by-law": ("crates/worth-home/src/replay.rs",
                                       "fn bypass<'a>(b: &'a K) -> ManualMerge<'a> { ManualMerge::Escalate { blind: b } }"),
    "relational-stage-laws": ("crates/worth-home/src/merge_preview.rs",
                              "fn bypass(s: &S, d: &mut D, c: &[C]) { let _ = check_stage(s, d, c, Transition::Undo.laws(), floors); }"),
    "relational-reconcile-by-law": ("crates/worth-home/src/transition.rs",
                                    "fn bypass(s: &S, d: Ds) { let _ = reconcile_by_law(Transition::Commit, V, s, d, floors); }"),
    "duration-micros-owner": ("crates/worth-sso/src/assertion.rs",
                              "fn bypass(d: Duration) -> u128 { d.as_micros() }"),
    "grant-parent-walk": ("crates/worth-home/src/later_revocations.rs", "fn bypass(g: &G) { g.parent_grant(); }"),
    "decl-declares-decision": ("crates/worth-query-decl/src/program/mod.rs", "pub use listed::sealed::Holds;"),
    "decl-program-assembly": ("crates/worth-query-host/src/builder.rs",
                              "fn bypass() { let _ = ProgramDecl::assemble(name, 1, &parts); }"),
    "signal-graph-owner": ("crates/worth-http/src/pending.rs",
                           "fn bypass() { let _ = worth_signal::Graph::<u64, u64>::new(); }"),
    **selftest_cases.STANDING_PLANTS, **selftest_cases.EXEC_PLANTS}
# Spellings a lexical rule could miss, planted into real files too.
LIVE_SPELLINGS = [
    ("shown-export-limit", "crates/worth-devtools/src/audit.rs", "fn bypass(s: S) { s.covered_range(u64::MAX); }"),
    ("shown-export-limit", "crates/worth-query-host/src/home/replica/source.rs", "fn bypass(s: S) { s.try_covered_range(u64::MAX); }"),
    ("store-export-frames", "crates/worth-store/src/replica/mod.rs", "fn bypass(r: R) { DurableRange::original_frames(&r); }"),
    ("retired-export-doors", "crates/worth-home/src/replica.rs", "fn bypass(s: S) { s.read_durable_range(0, 1); }"),
    ("store-wal-progress", "crates/worth-store/src/replica/transfer.rs", "fn bypass(s: S) { WalLog::synced_through(&s.wal); }"),
    ("exec-thread-import", "crates/worth-signal/src/lib.rs",
     "use std as platform; use platform::thread as workers; fn run() { workers::spawn(|| ()); }"),
    ("exec-thread-import", "crates/worth-store/src/store.rs", "use std::*; use thread::{spawn};"),
    ("exec-worker-creation", "crates/worth-id/src/lib.rs", "fn run() { rayon::join(f, g); }"),
    ("exec-worker-creation", "crates/worth-id/src/lib.rs", "fn run() { use rayon as pool; }"),
    ("exec-worker-creation", "crates/worth-merge/src/lib.rs", "extern crate rayon as pool; fn run() {}"),
    ("exec-worker-creation", "crates/worth-relational/src/lib.rs", "fn bypass() { std::thread::scope(|_| ()); }"),
    ("exec-worker-creation", "crates/worth-id/src/lib.rs", "fn bypass() { std::thread::Builder::new(); }"),
    ("exec-worker-creation", "crates/worth-query-host/src/lib.rs", "use rayon::{prelude::*, join as fork};"),
    ("exec-thread-import", "crates/worth-merge/src/lib.rs", "fn bypass() { use std::{thread as workers}; }"),
    ("duration-micros-owner", "crates/worth-http/src/connection/deadlines.rs",
     "fn bypass(d: Duration) -> u128 { d.as_micros() }"),
    ("duration-micros-owner", "crates/worth-value/src/clock.rs", "fn bypass(d: Duration) -> u128 { d.as_micros() }"),
    ("duration-micros-owner", "crates/worth-net/src/lease.rs",
     "fn bypass(d: Duration) -> u128 { Duration::as_micros(&d) }"),
    ("duration-micros-owner", "crates/worth-net/src/server.rs",
     "fn bypass(d: std::time::Duration) -> u128 { use std::time::Duration as Span; Span::as_micros(&d) }"),
    ("grant-parent-walk", "crates/worth-query-host/src/home/governance.rs",
     "fn bypass(g: &Grant) -> Option<EntityId> { Grant::parent_grant(&g) }"),
    ("grant-parent-walk", "crates/worth-sso/src/lib.rs",
     "fn bypass(g: &[Grant]) { let _ = g.iter().map(Grant::parent_grant); }"),
    ("grant-parent-walk", "crates/worth-relational/src/constraints/branch_plane.rs",
     "fn bypass(g: &Grant) -> Option<EntityId> { g.parts().parent_grant }"),
    ("grant-parent-walk", "crates/worth-relational/src/constraints/grant_rows.rs",
     "fn bypass(g: &Grant) -> bool { g.parent_grant().is_some() }"),
    ("signal-graph-owner", "crates/worth-sso/src/rp/keys.rs", "fn bypass() { let _ = Graph::new(); }"),
    ("signal-graph-owner", "crates/worth-query-host/src/memo/store.rs",
     "type Reading = Graph<u64, u64>; fn bypass() { let _ = Reading::default(); }"),
    ("signal-graph-owner", "crates/worth-http/src/lib.rs",
     "fn bypass() { use worth_signal::{Batch, Graph as Edge}; }"),
    ("store-fuse-at-birth", "crates/worth-store/src/wal/segments.rs",
     "fn bypass(m: M) { let _ = crate::media::fused::FusedMedia::new::<D>(m); }"),
    ("home-effect-transitions", "crates/worth-relational/src/lib.rs", "fn bypass() { let _ = reserve_effect; }"),
    ("home-effect-transitions", "crates/worth-home/src/lib.rs", "fn bypass() { schedule_effect(row, next); }"),
    ("home-engine-open", "crates/worth-query-host/src/lib.rs", "fn bypass() { ReadView::at(schema, root, audience, None); }"),
    ("home-admit-on-root", "crates/worth-query-host/src/lib.rs", "fn bypass() { Prepared::admit_on_root(p, r, at); }"),
    ("home-release-door", "crates/worth-home/src/merge_review.rs",
     "fn bypass(p: &CommitPreview, v: &[&ReadView]) { let _ = p.releases(v, None); }"),
    ("relational-live-footprint-door", "crates/worth-home/src/live/posture.rs", "fn bypass() { footprint::judged(f, c); }"),
    ("relational-commit-pipeline", "crates/worth-home/src/effects.rs",
     "fn bypass(tx: Tx) { let _ = crate::commit::seal(tx, w, b); }"),
    ("host-spine-write-doors", "crates/worth-query-host/src/session/secrets.rs",
     "fn bypass(c: &Core, who: Option<P>) { let _ = c.rel.begin(MAIN, who); }"),
    ("host-spine-write-doors", "crates/worth-query-host/src/home/governance.rs",
     "fn bypass(c: &Core) { let _ = c.rel.begin(MAIN, None); }"),
    ("store-full-sync-gate", "crates/worth-store/src/blob/writer.rs",
     'fn bypass(m: &dyn Media) { let _ = m.sync("x", crate::SyncStrength::Full); }'),
    ("authz-disclosed-field-construction", "crates/worth-devtools/src/field.rs",
     "fn bypass(c: bool) { take(DisclosedField::Withheld, if c { 1 } else { 2 }); }"),
    ("relational-transition-registry-exhaustive", "crates/worth-relational/src/lifecycle/transition.rs",
     "fn undecided(t: Transition) -> bool { match t { Transition::Commit => true, other => other.laws().invariants.enforced() } }"),
    ("relational-transition-registry-exhaustive", "crates/worth-relational/src/lifecycle/transition.rs",
     "const COPIED: TransitionLaws = TransitionLaws { manual_fields: ManualLaw::Escalate, ..Transition::Commit.laws() };"),
    ("relational-transition-registry-exhaustive", "crates/worth-relational/src/lifecycle/transition.rs",
     "fn undecided(t: Transition) -> bool { match t { Transition::Commit => true, _other => false } }"),
    ("relational-transition-registry-exhaustive", "crates/worth-relational/src/lifecycle/transition.rs",
     "fn undecided(t: Transition) -> bool { match t { Transition::Commit => true, x if x.laws().invariants.enforced() => true, Transition::Undo => false } }"),
    ("relational-transition-registry-exhaustive", "crates/worth-relational/src/lifecycle/transition.rs",
     "fn undecided(t: Transition) -> bool { match t { Transition::Commit => true, (other) => false } }"),
    ("relational-transition-registry-exhaustive", "crates/worth-relational/src/lifecycle/transition.rs",
     "fn undecided(t: Transition) -> bool { matches!(t, _other) }"),
    ("relational-manual-merge-by-law", "crates/worth-home/src/merge_preview.rs",
     "fn bypass() -> ManualMerge<'static> { crate::git::ManualMerge::Off }"),
    ("sha2-derivation-owner", "crates/worth-relational/src/view/posture.rs",
     "use sha2::{Digest as _, Sha256 as Hasher};"),
    *selftest_cases.STANDING_SPELLINGS, *selftest_cases.EXEC_SPELLINGS]
LIVE_CONTROLS = [
    ("a radius parameter is not a thread pool", "crates/worth-id/src/lib.rs",
     "fn radius(rayon: u32) -> u32 { rayon }"),
    ("test threads stay outside production", "crates/worth-signal/src/lib.rs",
     "#[cfg(test)] mod tests { use std::thread; use rayon::join; fn run() { thread::spawn(|| ()); } }"),
    ("an ordered sync is not a full sync", "crates/worth-store/src/wal/group_commit.rs",
     'fn ordered(m: &dyn Media) { let _ = m.sync("x", SyncStrength::Barrier); }'),
    ("matching on a DisclosedField is not building one", "crates/worth-devtools/src/field.rs",
     "fn hidden(f: &DisclosedField) -> bool { matches!(f, DisclosedField::Withheld) }"),
    ("a registry row matched by name is decided", "crates/worth-relational/src/lifecycle/transition.rs",
     "const fn decided(t: Transition) -> bool { matches!(t, Transition::Commit | Transition::Revert) }"),
    ("a `let` binding in the registry is no catch-all", "crates/worth-relational/src/lifecycle/transition.rs",
     "const fn named(t: Transition) -> TransitionLaws { let laws = t.laws(); laws }"),
    ("comments, strings and cfg(test) never count", "crates/worth-store/src/store.rs",
     '// s.inner.remove("x")\nconst S: &str = "FusedMedia::new(m)";\n#[cfg(test)]\nmod t { fn f(s: &S) { s.inner.remove("x"); } }'),
    *selftest_cases.STANDING_CONTROLS]


def planted(ws: Workspace, rel: str, text: str) -> Workspace:
    unit = next(u for u in ws.units if u.rel == rel)
    source = (ROOT / rel).read_text() + "\n" + text + "\n"
    units = [Unit(u.crate, u.rel, u.module, source) if u is unit else u for u in ws.units]
    return Workspace(ws.root, units, ws.deps)


def live_cases(report: Report) -> None:
    ws = load(ROOT)
    manifest = check.load_manifest(HERE / "chokepoints.json")
    check.include_consumers(ws, manifest)
    base, scan = check.run(ws, manifest), check.memoized()
    report.expect("live: the real manifest holds on the real tree", not base, base)
    ids = {r["id"] for r in manifest["confine"]}
    report.expect("live: every real confinement rule has a plant", ids == set(LIVE_PLANTS), sorted(ids ^ set(LIVE_PLANTS)))
    report.expect("live: confinement rule ids are unique", len(ids) == len(manifest["confine"]), sorted(ids))
    report.expect("live: a memoized check reports what a fresh one does", check.run(ws, manifest, scan) == base)
    for rid, (rel, text) in sorted(LIVE_PLANTS.items()):
        out = [e for e in check.run(planted(ws, rel, text), manifest, scan) if f"[{rid}]" in e]
        report.pair(f"live confine {rid}", [e for e in base if f"[{rid}]" in e], out)
    for rid, rel, text in LIVE_SPELLINGS:
        out = [e for e in check.run(planted(ws, rel, text), manifest, scan) if f"[{rid}]" in e]
        report.pair(f"live confine {rid}: {text.split('{', 1)[1].strip()[:48]}", [], out)
    for label, rel, text in LIVE_CONTROLS:
        out = check.run(planted(ws, rel, text), manifest, scan)
        report.expect(f"live control: {label}", out == base, out)
    for seal in manifest["seals"]:
        out = [e for e in check.run(widened(ws, seal), {"confine": [], "seals": [seal]}) if f"[{seal['id']}]" in e]
        report.pair(f"live seal {seal['id']}", [e for e in base if f"[{seal['id']}]" in e], out)


def widened(ws: Workspace, seal: dict) -> Workspace:
    """The workspace with the sealed item's declared visibility widened to `pub`."""
    unit = next(u for u in ws.units if u.rel == seal["file"])
    src = copy.deepcopy(unit.src)
    owner, dot, rest = seal["item"].partition(".")
    if dot:
        for t in src.types:
            if t.name == owner:
                t.fields = [(n, "pub" if n == rest else v, ty) for n, v, ty in t.fields]
    else:
        owner, _, name = seal["item"].rpartition("::")
        for f in src.fns:
            if f.name == name and (f.owner or "") == owner:
                f.vis = "pub"
        for t in src.types:
            if not owner and t.name == name:
                t.vis = "pub"
    wide = Unit(unit.crate, unit.rel, unit.module, unit.text)
    wide.src = src
    units = [wide if u is unit else u for u in ws.units]
    return Workspace(ws.root, units, ws.deps)


def main() -> int:
    report = Report()
    lexer_cases(report)
    ast_cases(report)
    selftest_cases.pattern_cases(report)
    selftest_cases.check_cases(report)
    selftest_cases.discover_cases(report)
    live_cases(report)
    print("survivors:", report.fails)
    return 1 if report.fails else 0


if __name__ == "__main__":
    sys.exit(main())
