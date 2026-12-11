"""Synthetic clean-versus-mutant cases for `--check` and `--discover`.

Each case builds a tiny workspace in memory (repository-relative path ->
source) and runs one rule or analysis on a clean version, which must stay
quiet, and on a mutant carrying one real defect, which must be reported.
"""

from __future__ import annotations

import check
import discover
import workspace

HOST = "crates/worth-query-host/src"
REL = "crates/worth-relational/src"
STORE = "crates/worth-store/src"


def errors(files: dict[str, str], confine=(), seals=()) -> list[str]:
    return check.run(workspace.load(None, files), {"confine": list(confine), "seals": list(seals)})


def found(files: dict[str, str], key: str) -> list[dict]:
    return discover.run(workspace.load(None, files))[key]


def rule(rid, match, allow, crates=None):
    out = {"id": rid, "match": match, "allow": allow, "why": "planted"}
    if crates:
        out["crates"] = crates
    return out


# -- --check: one (label, rule, clean files, mutant files) per match kind -----

DOOR = f"{HOST}/home/fenced.rs"
DOOR_SRC = "impl Core {\n    fn decide(&self) { let _ = self.rel.view(b, a, None); }\n}\n"
READ = rule("read", {"kind": "method", "receivers": ["rel"], "names": ["view", "posture"]},
            [{"file": DOOR, "fn": "Core::decide"}])
WRITE = rule("write", {"kind": "method", "receivers": ["rel"], "names": ["begin"], "arg_starts": ["Some"]},
             [{"file": f"{HOST}/home/mod.rs", "fn": "Core::open_tx"}])
WRITE_DOOR = {f"{HOST}/home/mod.rs": "impl Core { fn open_tx(&self) { self.rel.begin(b, Some(p)); } }\n"}
FUSE = rule("fuse", {"kind": "path", "call": True, "paths": [["FusedMedia", "new"]]},
            [{"file": f"{STORE}/store.rs", "fn": "Store::recovered"}])
FUSE_SRC = "impl Store {\n    fn recovered(m: M) { let f = FusedMedia::new(m); }\n"
OS = rule("os", {"kind": "ident", "names": ["fs", "OpenOptions"]}, [{"dir": f"{STORE}/media"}])
DEVICE = rule("device", {"kind": "trait_impl", "trait": "Media"}, [{"dir": f"{STORE}/media"}])
BUILT = rule("built", {"kind": "construct", "type": "DisclosedField", "variants": ["Value", "Withheld"]},
             [{"crate": "worth-authz"}])
AUTHZ = {"crates/worth-authz/src/row.rs": "fn decide() -> DisclosedField { DisclosedField::Withheld }\n"}
IMPORT = rule("import", {"kind": "use", "path": ["media", "FusedMedia"]}, [{"file": f"{STORE}/store.rs"}])

CHECK_CASES = [
    ("method call, receiver-confined", READ,
     {DOOR: DOOR_SRC, f"{HOST}/a.rs": "fn f(c: &Core) { let _ = c.view(b); /* c.rel.view(x) */ }\n"},
     {DOOR: DOOR_SRC, f"{HOST}/a.rs": "fn f(c: &Core) { let _ = c.rel.view(b, a, None); }\n"}),
    ("method call, fn-confined inside the door file", READ,
     {DOOR: DOOR_SRC},
     {DOOR: DOOR_SRC + "impl Core { fn sneak(&self) { self.rel.posture(b, a); } }\n"}),
    ("method call with an authenticated argument", WRITE,
     {**WRITE_DOOR, f"{HOST}/gov.rs": "fn f(c: &Core) { c.rel.begin(MAIN, None); }\n"},
     {**WRITE_DOOR, f"{HOST}/gov.rs": "fn f(c: &Core) { c.rel.begin(MAIN, Some(p)); }\n"}),
    ("path call, fn-confined", FUSE,
     {f"{STORE}/store.rs": FUSE_SRC + "}\n"},
     {f"{STORE}/store.rs": FUSE_SRC + "    fn other(m: M) { FusedMedia::new(m); }\n}\n"}),
    ("identifier, string and cfg(test) never count", OS,
     {f"{STORE}/media/fs.rs": "use std::fs;\n", f"{STORE}/wal.rs":
      'const S: &str = "std::fs::remove_file";\n#[cfg(test)]\nmod t { use std::fs; }\n'},
     {f"{STORE}/media/fs.rs": "use std::fs;\n", f"{STORE}/wal.rs": "fn f() { std::fs::remove_file(p); }\n"}),
    ("trait impl", DEVICE,
     {f"{STORE}/media/ram.rs": "impl Media for Ram {}\n"},
     {f"{STORE}/media/ram.rs": "impl Media for Ram {}\n", f"{REL}/x.rs": "impl worth_store::Media for X {}\n"}),
    ("construction, not a match pattern", BUILT,
     {**AUTHZ, "crates/worth-devtools/src/f.rs":
      "fn f(x: Option<DisclosedField>) { match x { Some(DisclosedField::Withheld) => 1, _ => 2 }; }\n"},
     {**AUTHZ, "crates/worth-devtools/src/f.rs": "fn f() -> DisclosedField { DisclosedField::Withheld }\n"}),
    ("import", IMPORT,
     {f"{STORE}/store.rs": "use crate::media::FusedMedia;\n"},
     {f"{STORE}/store.rs": "use crate::media::FusedMedia;\n", f"{STORE}/wal.rs": "use crate::media::{FusedMedia};\n"}),
]

SEAL = {"id": "seal", "file": f"{STORE}/media/fused.rs", "item": "FusedMedia.inner", "max": "private", "why": "planted"}
SEAL_FN = {"id": "seal-fn", "file": DOOR, "item": "Core::decide", "max": "private", "why": "planted"}
SEAL_CASES = [
    ("field seal", SEAL, {SEAL["file"]: "pub(crate) struct FusedMedia { inner: Arc<dyn Media> }\n"},
     {SEAL["file"]: "pub(crate) struct FusedMedia { pub(super) inner: Arc<dyn Media> }\n"}),
    ("method seal", SEAL_FN, {DOOR: DOOR_SRC}, {DOOR: DOOR_SRC.replace("    fn decide", "    pub(crate) fn decide")}),
]


def check_cases(report) -> None:
    for label, r, clean, mutant in CHECK_CASES:
        report.pair(f"check {label}", errors(clean, [r]), [e for e in errors(mutant, [r]) if f"[{r['id']}]" in e])
    for label, seal, clean, mutant in SEAL_CASES:
        report.pair(f"check {label}", errors(clean, seals=[seal]), errors(mutant, seals=[seal]))
    stale = errors({f"{STORE}/store.rs": "fn f() {}\n"}, [FUSE])
    report.expect("check stale allow entry is an error", any("matches nothing" in e for e in stale), stale)
    gone = errors({f"{STORE}/media/fused.rs": "struct Other;\n"}, seals=[SEAL])
    report.expect("check missing sealed item is an error", any("no longer exists" in e for e in gone), gone)


# -- --discover: one (label, analysis key, clean files, mutant files) each ----

def lower_and_host(rel_body: str, host_body: str) -> dict[str, str]:
    return {f"{REL}/home/drive.rs": rel_body, f"{HOST}/home/mod.rs": host_body}


DRIVE = "impl Home {\n    pub fn drive_effects(&self, n: u64) -> u64 {\n        n\n    }\n}\n"
GUARDED = "fn c{n}(s: &S) {{ s.check_branch(); s.publish_rows(); }}\n"
GUARD_DEF = "fn check_branch() {}\nfn publish_rows() {}\n"
SINK = "pub(crate) fn rewalk_log(x: u8) -> u8 {\n    let a = x;\n    let b = a;\n    let c = b;\n    c\n}\n"
CALLER = "fn f{n}() {{ rewalk_log(1); }}\n"
TIGHT_DEF = "pub(crate) fn sealable() {}\nfn own() { sealable(); }\n"

DISCOVER_CASES = [
    ("unwired engine capability", "unwired_capability",
     lower_and_host(DRIVE, "fn run(h: &Home) { h.drive_effects(1); }\n"),
     lower_and_host(DRIVE, "fn run(h: &Home) { h.subscribe(1); }\n")),
    ("unwired capability reached transitively", "unwired_capability",
     {**lower_and_host(DRIVE + "pub fn tick(h: &Home) { h.drive_effects(0); }\n",
                       "fn run(h: &Home) { tick(h); }\n")},
     {**lower_and_host(DRIVE + "pub fn tick(h: &Home) { h.subscribe(0); }\n",
                       "fn run(h: &Home) { tick(h); }\n")}),
    ("dummy constant argument", "dummy_arguments",
     lower_and_host("pub fn plan(a: u8, b: Option<u8>) {}\n", "fn run() { plan(1, Some(2)); }\n"),
     lower_and_host("pub fn plan(a: u8, b: Option<u8>) {}\n", "fn run() { plan(1, None); }\n")),
    ("constant-stub body", "constant_stubs",
     {f"{REL}/derived/naming.rs": "impl LineageSource for Tracked {\n    fn visible(&mut self) -> Result<bool, E> {\n"
                                   "        self.reader.can_see()\n    }\n}\n"},
     {f"{REL}/derived/naming.rs": "impl LineageSource for Tracked {\n    fn visible(&mut self) -> Result<bool, E> {\n"
                                   "        Ok(true)\n    }\n}\n"}),
    ("module-level sink fan-in", "sink_fan_in",
     {f"{REL}/wal/walk.rs": SINK, **{f"{REL}/m{n}.rs": CALLER.format(n=n) for n in range(2)}},
     {f"{REL}/wal/walk.rs": SINK, **{f"{REL}/m{n}.rs": CALLER.format(n=n) for n in range(3)}}),
    ("visibility tightening", "visibility_tightening",
     {f"{REL}/a/mod.rs": TIGHT_DEF, f"{REL}/b.rs": "fn f() { sealable(); }\n", f"{REL}/c.rs": "fn g() { sealable(); }\n"},
     {f"{REL}/a/mod.rs": TIGHT_DEF, f"{REL}/b.rs": "fn f() {}\n", f"{REL}/c.rs": "fn g() {}\n"}),
    ("deviant guard omission", "deviant_guards",
     {f"{REL}/g.rs": GUARD_DEF + "".join(GUARDED.format(n=n) for n in range(6))},
     {f"{REL}/g.rs": GUARD_DEF + "".join(GUARDED.format(n=n) for n in range(5))
      + "fn c9(s: &S) { s.publish_rows(); }\n"}),
    ("deviant guard must come first", "deviant_guards",
     {f"{REL}/g.rs": GUARD_DEF + "".join(GUARDED.format(n=n) for n in range(6))},
     {f"{REL}/g.rs": GUARD_DEF + "".join(GUARDED.format(n=n) for n in range(5))
      + "fn c9(s: &S) { s.publish_rows(); s.check_branch(); }\n"}),
]


def discover_cases(report) -> None:
    for label, key, clean, mutant in DISCOVER_CASES:
        report.pair(f"discover {label}", found(clean, key), found(mutant, key))
    # A parent-module user narrows to pub(super); a wider signature blocks a type.
    sup = found({f"{REL}/a/mod.rs": "fn f() { leaf(); }\n", f"{REL}/a/b.rs": "pub(crate) fn leaf() {}\n"},
                "visibility_tightening")
    report.expect("discover parent-only user narrows to pub(super)", [r["to"] for r in sup] == ["pub(super)"], sup)
    blocked = found({f"{REL}/a.rs": "pub(crate) struct Lease;\npub(crate) fn take() -> Lease { Lease }\n",
                     f"{REL}/b.rs": "fn f() { take(); }\n"}, "visibility_tightening")
    lease = [r for r in blocked if r["item"] == "Lease"]
    report.expect("discover type in a wider signature is blocked",
                  bool(lease) and lease[0]["blocked_by"] == ["take (pub(crate))"], blocked)
    hoist = {f"{REL}/g.rs": GUARD_DEF + "".join(GUARDED.format(n=n) for n in range(5))
             + "fn c9(s: &S) { s.publish_rows(); }\nfn top(s: &S) { s.check_branch(); c9(s); }\n"}
    report.pair("discover deviant guard hoisted into every caller", found(hoist, "deviant_guards"),
                found({f"{REL}/g.rs": hoist[f"{REL}/g.rs"].replace("s.check_branch(); c9", "c9")},
                      "deviant_guards"))
