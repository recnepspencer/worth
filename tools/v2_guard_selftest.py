#!/usr/bin/env python3
"""Plant one violation per v2_guard rule in a scratch copy and require each to be reported.

Usage: python3 tools/v2_guard_selftest.py
"""

import pathlib, shutil, subprocess, sys, tempfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
SCRATCH = tempfile.TemporaryDirectory(prefix="v2-guard-")
S = pathlib.Path(SCRATCH.name)
for part in ("crates", "packages", "tools", "proofs"):
    shutil.copytree(ROOT / part, S / part, ignore=shutil.ignore_patterns("target", ".lake"))
shutil.copy(ROOT / "Cargo.toml", S / "Cargo.toml")


NET_MANIFEST = '[package]\nname = "worth-net"\nversion = "0.1.0"\nedition = "2024"\n'


def run():
    return subprocess.run([sys.executable, str(S/'tools/v2_guard.py')], capture_output=True, text=True).stdout
base = run(); assert ' 0 errors' in base, base
P = lambda r: S/r
cases = [
 ("dag", 'crates/worth-ptree/Cargo.toml', '[dependencies]\n', '[dependencies]\nworth-value.workspace = true\n', 'not an allowed dependency'),
 ("exec value", 'crates/worth-exec/Cargo.toml', '[dev-dependencies]\n', '[dependencies]\nworth-value.workspace = true\n\n[dev-dependencies]\n', 'not an allowed dependency'),
 ("serde cargo", 'crates/worth-exec/Cargo.toml', '[dev-dependencies]', '[dependencies]\nserde = "1"\n[dev-dependencies]', 'serde (serde) is banned'),
 ("serde derive", 'crates/worth-exec/src/error.rs', '#[derive(', '#[derive(Deserialize, ', 'serde is banned'),
 ("serde_json", 'crates/worth-id/src/stamp.rs', '\nuse ', '\nuse serde_json::Value;\nuse ', 'serde_json'),
 ("file lines", 'crates/worth-exec/src/budget.rs', '\nuse ', '\n'*400 + 'use ', 'exceeds 400'),
 ("forbid", 'crates/worth-exec/src/lib.rs', '#![forbid(unsafe_code)]', '', 'forbid(unsafe_code)'),
 ("unsafe", 'crates/worth-exec/src/budget.rs', '\nuse ', '\nfn f() { unsafe {} }\nuse ', 'unsafe code is forbidden'),
 ("two errors", 'crates/worth-exec/src/budget.rs', '\nuse ', '\npub enum BudgetError { A }\nuse ', 'one public `Error` enum'),
 ("dyn any", 'crates/worth-exec/src/budget.rs', '\nuse ', '\nfn f(_: &dyn std::any::Any) {}\nuse ', '`dyn Any`'),
 ("for_test", 'crates/worth-exec/src/budget.rs', '\nuse ', '\nfn reset_for_test() {}\nuse ', '_for_test'),
 ("seam", 'crates/worth-exec/src/budget.rs', '\nuse ', '\npub trait Backend { fn go(&self); }\nuse ', 'pub trait `Backend`'),
 ("dyn seam", 'crates/worth-exec/src/budget.rs', '\nuse ', '\ntrait Backend {}\nfn f(_: &dyn Backend) {}\nuse ', '`dyn Backend`'),
 ("mirror", 'proofs/lean/secret_custody/SecretEnvelopeRedaction.lean', '\n', '\n-- proof' + '-mirror: abc\n', 'pins are banned'),
 ("generics", 'crates/worth-exec/src/budget.rs', '\nuse ', '\npub fn g<A, B, C, D, E, F, G>() {}\nuse ', '7 generic params'),
 ("args", 'crates/worth-exec/src/budget.rs', '\nuse ', '\npub fn h(&self_: u8, a: u8, b: u8, c: (u8, u8), d: u8, e: u8, f: u8) {}\nuse ', '7 positional args'),
 ("pub mod", 'crates/worth-exec/src/lib.rs', 'mod budget;', 'pub mod budget;', '`pub mod`'),
 ("glob", 'crates/worth-exec/src/lib.rs', 'mod budget;', 'mod budget;\npub use budget::*;', 'glob `pub use`'),
 ("pub field", 'crates/worth-exec/src/budget.rs', '\nuse ', '\npub struct Leak { pub x: u8 }\nuse ', 'pub fields without'),
 ("pub tuple field", 'crates/worth-exec/src/budget.rs', '\nuse ', '\npub struct Leak(pub u8);\nuse ', 'pub fields without'),
 ("doctest", 'crates/worth-exec/src/lib.rs', '//! ```\n', '//! ```\n' + '//! let _ = 1;\n'*15, 'caller doc-test is'),
 ("test name", 'crates/worth-exec/tests/suite.rs', '\nmod suite', '\n#[test]\nfn hardening_r4() {}\nmod suite', 'not named for a behaviour'),
 ("cfg test", 'crates/worth-exec/src/budget.rs', '\nuse ', '\n#[cfg(test)]\nmod t {}\nuse ', 'cfg(test)'),
 ("layout", None, {'crates/worth-exec/tests/other.rs': '#[test]\nfn some_behaviour_holds() {}\n'}, None,
  'only tests/suite.rs'),
 ("dyn any path", 'crates/worth-exec/src/budget.rs', '\nuse ', '\nuse std::any;\nfn f(_: &dyn any::Any) {}\nuse ', '`dyn Any`'),
 ("any import", 'crates/worth-exec/src/budget.rs', '\nuse ', '\nuse core::any::Any;\nuse ', '`Any` erasure is banned'),
 ("dyn any outside 1-13", None, {'crates/worth-net/Cargo.toml': NET_MANIFEST,
                                 'crates/worth-net/src/lib.rs': 'fn f(_: Box<dyn ::std::any::Any + Send>) {}\n'},
  'crates/worth-net', 'crates/worth-net/src/lib.rs:1: `dyn Any` is banned'),
 ("clock", 'crates/worth-exec/src/budget.rs', '\nuse ', '\nfn f() { let _ = std::time::Instant::now(); }\nuse ', 'OS time'),
 ("rng", 'crates/worth-exec/src/budget.rs', '\nuse ', '\nfn f() { let _ = rand::thread_rng(); }\nuse ', 'OS randomness'),
 ("hashmap", 'crates/worth-merge/src/plan.rs', '\nuse ', '\nuse std::collections::HashMap;\nuse ', 'hash collections'),
 ("inline always", 'crates/worth-exec/src/budget.rs', '\nuse ', '\n#[inline(always)]\nfn big() {\n' + '    let _ = 1;\n'*16 + '}\nuse ', '#[inline(always)]'),
 ("tt muncher", 'crates/worth-exec/src/budget.rs', '\nuse ', '\nmacro_rules! m { () => {}; ($x:tt $($r:tt)*) => { m!($($r)*) }; }\nuse ', 'recursive TT-muncher'),
 ("userland firewall", 'packages/worth-review-pkg/Cargo.toml', '[dependencies]\n', '[dependencies]\nworth-store.workspace = true\n', 'userland package depends on worth-store'),
 ("userland json", 'packages/worth-review-pkg/Cargo.toml', '[dependencies]\n', '[dependencies]\nserde_json = "1"\n', 'serde_json is banned behind the consumer facade'),
 ("userland renamed core", 'packages/worth-review-pkg/Cargo.toml', '[dependencies]\n', '[dependencies]\nstore = { package = "worth-store", path = "../../crates/worth-store" }\n', 'userland package depends on worth-store'),
 ("userland renamed json", 'packages/worth-review-pkg/Cargo.toml', '[dependencies]\n', '[dependencies]\njson = { package = "serde_json", version = "1" }\n', 'serde_json is banned behind the consumer facade'),
 ("inline warn", 'crates/worth-exec/src/budget.rs', '\nuse ', '\n#[inline]\npub fn big() {\n' + '    let _ = 1;\n'*26 + '}\nuse ', 'warning: crates/worth-exec/src/budget.rs:'),
]
fails = 0
for label, rel, old, new, expect in cases:
    if rel is None:  # files planted beside the tree, and optionally a new workspace member
        manifest = P('Cargo.toml').read_text()
        if new:
            P('Cargo.toml').write_text(manifest.replace('members = [', f'members = [\n    "{new}",', 1))
        for planted, content in old.items():
            P(planted).parent.mkdir(parents=True, exist_ok=True)
            P(planted).write_text(content)
        out = run()
        for planted in old:
            P(planted).unlink()
        if new:
            shutil.rmtree(P(new))
        P('Cargo.toml').write_text(manifest)
    else:
        path = P(rel); text = path.read_text(); assert old in text, (label, old)
        path.write_text(text.replace(old, new, 1)); out = run(); path.write_text(text)
    hit = expect in out
    fails += not hit
    print(('KILLED ' if hit else 'SURVIVED ') + label + ('' if hit else '\n' + out[-600:]))
assert ' 0 errors' in run()

# Blast radius follows declared dependencies: once worth-exec also declares
# worth-id, worth-id gains exactly one dependent, and its blast grows by exactly
# worth-exec's prod LOC (worth-exec's own dependents already reach worth-id).
def radius_rows(out):
    rows = {}
    for line in out.splitlines():
        cells = [c.strip().replace(',', '') for c in line.split('|')[1:-1]]
        if len(cells) == 4 and cells[0].startswith('worth-'):
            rows[cells[0]] = tuple(int(c) for c in cells[1:])
    return rows
blast_args = [sys.executable, str(S/'tools/v2_guard.py'), '--blast-radius']
before = radius_rows(subprocess.run(blast_args, capture_output=True, text=True).stdout)
exec_manifest = P('crates/worth-exec/Cargo.toml'); text = exec_manifest.read_text()
assert '[dependencies]' not in text and 'worth-id' not in text, 'blast-radius plant must add a new edge'
exec_manifest.write_text(text.replace('[dev-dependencies]\n', '[dependencies]\nworth-id.workspace = true\n\n[dev-dependencies]\n', 1))
radius = subprocess.run(blast_args, capture_output=True, text=True).stdout
exec_manifest.write_text(text)
after = radius_rows(radius)
id_before, id_after, exec_loc = before['worth-id'], after['worth-id'], before['worth-exec'][0]
blast_hit = (id_after[1] == id_before[1] + 1 and id_after[2] == id_before[2] + exec_loc
             and 'critical path (LOC):' in radius)
fails += not blast_hit
print(('KILLED ' if blast_hit else 'SURVIVED ') + 'blast radius' + ('' if blast_hit else '\n' + radius[-600:]))
# A cyclic manifest is reported, not a recursion crash.
id_manifest = P('crates/worth-id/Cargo.toml'); id_text = id_manifest.read_text()
exec_manifest.write_text(text.replace('[dev-dependencies]\n', '[dependencies]\nworth-id.workspace = true\n\n[dev-dependencies]\n', 1))
id_manifest.write_text(id_text.replace('[lints]', '[dependencies]\nworth-exec.workspace = true\n\n[lints]', 1) if '[dependencies]' not in id_text
                       else id_text.replace('[dependencies]\n', '[dependencies]\nworth-exec.workspace = true\n', 1))
cyclic = subprocess.run([sys.executable, str(S/'tools/v2_guard.py'), '--blast-radius'], capture_output=True, text=True)
exec_manifest.write_text(text); id_manifest.write_text(id_text)
cycle_hit = 'dependency cycle through' in cyclic.stdout and 'Traceback' not in cyclic.stderr and cyclic.returncode == 1
fails += not cycle_hit
print(('KILLED ' if cycle_hit else 'SURVIVED ') + 'blast radius cycle' + ('' if cycle_hit else '\n' + (cyclic.stdout + cyclic.stderr)[-600:]))
print('survivors:', fails); sys.exit(1 if fails else 0)
