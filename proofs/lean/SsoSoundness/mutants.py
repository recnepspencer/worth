#!/usr/bin/env python3
"""Kill the single sign-on soundness models' mutants.

Usage: python3 proofs/lean/SsoSoundness/mutants.py

Each mutant copies this project to a temporary directory, plants one
realistic defect (a disjunction for the hybrid conjunction, a classical
token let through on the hybrid-only policy, a bound purpose opening for
another, a step-up challenge without its intent, a spent nonce answered
again, a suspended subject's refusal told apart from an unknown one's, a
wrong wire vector) and requires `lake build` to fail: a theorem or a
conformance vector production must also produce must notice. The checkout
is never edited.
"""

from __future__ import annotations

import pathlib
import shutil
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
LAKE = pathlib.Path.home() / ".elan" / "bin" / "lake"

# (label, file, production text (exactly once), mutant text)
H = "HybridSig.lean"
P = "PurposeAttenuation.lean"
S = "StepUpSoundness.lean"
A = "AuthNonInterference.lean"
MUTANTS: list[tuple[str, str, str, str]] = [
    ("(a) either hybrid half suffices", H,
     "  else key.mlDsa65 signed (signature.take mlDsa65Signature) &&\n",
     "  else key.mlDsa65 signed (signature.take mlDsa65Signature) ||\n"),
    ("(b) a classical token passes the hybrid-only policy", H,
     "  | .interop _, .hybridPqOnly => false",
     "  | .interop alg, .hybridPqOnly => (interopKey key alg).elim false (fun v => v signed signature)"),
    ("a classical algorithm passes unlisted", H,
     "    algs.contains alg && (interopKey key alg)",
     "    (interopKey key alg)"),
    ("a bound allow opens for any declared purpose", P,
     "  | some purpose => acting == some purpose",
     "  | some _ => acting.isSome"),
    ("a declared purpose lifts a deny", P,
     "  grant.effect == .deny || admits grant.purpose acting",
     "  admits grant.purpose acting"),
    ("a suspended principal's token opens a session", P,
     "      if standing = .active then some",
     "      if true then some"),
    ("the session drops its token's purpose", P,
     "some { principal := principal, purpose := claims.purpose }",
     "some { principal := principal, purpose := none }"),
    ("the step-up intent omits the action payload digest", S,
     "(a.name, a.version, subject, payloadDigest)",
     "(a.name, a.version, subject, (0 : Nat))"),
    ("(c) the step-up challenge omits the intent", S,
     "  domain ++ key ++ intent ++ coverage ++ nonce",
     "  domain ++ key ++ coverage ++ nonce"),
    ("the step-up challenge is not checked", S,
     "    else if presented.signed ≠ preimage subject request.intent request.coverage presented.nonce\n"
     "    then none\n",
     ""),
    ("an accepted nonce is not spent", S,
     "    else some (c.subject, spend state nonce)",
     "    else some (c.subject, state)"),
    ("a lapsed ceremony is answered", S,
     "c.kind ≠ kind ∨ c.expiresAt ≤ now ∨ nonce ∈ state.spent",
     "c.kind ≠ kind ∨ nonce ∈ state.spent"),
    ("another principal's step-up is accepted", S,
     "    if resolve subject ≠ some request.principal then none\n    else if",
     "    if"),
    ("a sign-in ceremony answers a step-up", S,
     "  match answer state .stepUp presented.nonce now with",
     "  match answer state .login presented.nonce now with"),
    ("the step-up domain names another version", S,
     "def domain : List UInt8 := \"worth.sso.stepup.v1\".toUTF8",
     "def domain : List UInt8 := \"worth.sso.stepup.v2\".toUTF8"),
    ("(d) a suspended subject's refusal differs from an unknown one's", A,
     "  | .error _ => refused route",
     "  | .error .suspended => { refused route with status := 403 }\n  | .error _ => refused route"),
    ("the token route names another error", A,
     "  | .token => oauthRefused \"invalid_grant\"",
     "  | .token => oauthRefused \"invalid_client\""),
]


def build(project: pathlib.Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run([str(LAKE), "build"], cwd=project, capture_output=True, text=True,
                          encoding="utf-8", errors="replace")


def kill(label: str, name: str, production: str, mutant: str) -> bool:
    source = (HERE / name).read_text(encoding="utf-8")
    if source.count(production) != 1:
        print(f"| {label} | stale: production text occurs {source.count(production)} times |")
        return False
    with tempfile.TemporaryDirectory() as scratch:
        project = pathlib.Path(scratch) / "SsoSoundness"
        shutil.copytree(HERE, project, ignore=shutil.ignore_patterns(".lake", "mutants.py"))
        (project / name).write_text(source.replace(production, mutant), encoding="utf-8")
        result = build(project)
    errors = (result.stdout + result.stderr).count("error:")
    killed = result.returncode != 0 and errors > 0
    print(f"| {label} | {'killed' if killed else 'SURVIVED'} | {errors} |")
    return killed


def main() -> int:
    if build(HERE).returncode != 0:
        print("the unmutated project does not build", file=sys.stderr)
        return 1
    print("| Mutant | Result | Lean errors |\n|---|---|---|")
    survivors = [m[0] for m in MUTANTS if not kill(*m)]
    for label in survivors:
        print(f"survived: {label}", file=sys.stderr)
    return 1 if survivors else 0


if __name__ == "__main__":
    sys.exit(main())
