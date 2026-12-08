#!/usr/bin/env python3
"""Plant one violation per v2_guard rule in a scratch copy and require each to be reported.

Usage: python3 tools/v2_guard_selftest.py
"""

import pathlib, shutil, subprocess, sys, tempfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
SCRATCH = tempfile.TemporaryDirectory(prefix="v2-guard-")
S = pathlib.Path(SCRATCH.name)
for part in ("crates", "tools", "proofs"):
    shutil.copytree(ROOT / part, S / part, ignore=shutil.ignore_patterns("target", ".lake"))
shutil.copy(ROOT / "Cargo.toml", S / "Cargo.toml")


def run():
    return subprocess.run([sys.executable, str(S/'tools/v2_guard.py')], capture_output=True, text=True).stdout
base = run(); assert ' 0 errors' in base, base
P = lambda r: S/r
cases = [
 ("dag", 'crates/worth-ptree/Cargo.toml', '[dependencies]\n', '[dependencies]\nworth-value.workspace = true\n', 'not an allowed dependency'),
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
 ("layout", None, None, None, 'only tests/suite.rs'),
 ("clock", 'crates/worth-exec/src/budget.rs', '\nuse ', '\nfn f() { let _ = std::time::Instant::now(); }\nuse ', 'OS time'),
 ("rng", 'crates/worth-exec/src/budget.rs', '\nuse ', '\nfn f() { let _ = rand::thread_rng(); }\nuse ', 'OS randomness'),
 ("hashmap", 'crates/worth-merge/src/plan.rs', '\nuse ', '\nuse std::collections::HashMap;\nuse ', 'hash collections'),
 ("inline always", 'crates/worth-exec/src/budget.rs', '\nuse ', '\n#[inline(always)]\nfn big() {\n' + '    let _ = 1;\n'*16 + '}\nuse ', '#[inline(always)]'),
 ("tt muncher", 'crates/worth-exec/src/budget.rs', '\nuse ', '\nmacro_rules! m { () => {}; ($x:tt $($r:tt)*) => { m!($($r)*) }; }\nuse ', 'recursive TT-muncher'),
 ("inline warn", 'crates/worth-exec/src/budget.rs', '\nuse ', '\n#[inline]\npub fn big() {\n' + '    let _ = 1;\n'*26 + '}\nuse ', 'warning: crates/worth-exec/src/budget.rs:'),
]
fails = 0
for label, rel, old, new, expect in cases:
    if rel is None:  # a stray integration test beside the suite
        extra = P('crates/worth-exec/tests/other.rs'); extra.write_text('#[test]\nfn some_behaviour_holds() {}\n')
        out = run(); extra.unlink()
    else:
        path = P(rel); text = path.read_text(); assert old in text, (label, old)
        path.write_text(text.replace(old, new, 1)); out = run(); path.write_text(text)
    hit = expect in out
    fails += not hit
    print(('KILLED ' if hit else 'SURVIVED ') + label + ('' if hit else '\n' + out[-600:]))
assert ' 0 errors' in run()
print('survivors:', fails); sys.exit(1 if fails else 0)
