# Modal gesture, clock, and rooted capability authorization

Authorization takes place on the serving branch. A modal gesture needs the
branch and fork abilities and a live principal at both ends of its lifecycle.
The Home clock advances only after the caller presents its installed handle
and the first pump step is admitted. Later steps check principal expiry
independently. A rooted capability evaluates every hop against the exact
requested root and resource.

The checked model explores both authorization outcomes, principal expiry,
changes in protection, refused clock admission, and two- and three-edge
resource paths. The two mutant modules remove a single modeled guarantee.
Recorded Rust decisions are replayed using `AuthorizationTrace.qnt`.

```sh
quint typecheck specs/quint/auth/Authorization.qnt
quint run specs/quint/auth/Authorization.qnt --main=AuthorizationChecked \
  --invariant=invariant --max-samples=1000 --max-steps=18
quint verify specs/quint/auth/Authorization.qnt --main=AuthorizationChecked \
  --invariants ExpiredPrincipalCannotAdoptGestureOrAdvanceStep \
  UnauthorizedPrincipalCannotBeginOrAdoptGestureOrAdvanceClock \
  RefusedCatchUpLeavesHomeClockUnchanged MultiHopRootedCapabilityCannotBeForged \
  --max-steps=8

python3 tools/quint/run_quint.py refute specs/quint/auth/AuthorizationMutants.qnt \
  AdoptionWithoutExpiry ExpiredPrincipalCannotAdoptGestureOrAdvanceStep --verify 4
python3 tools/quint/run_quint.py refute specs/quint/auth/AuthorizationMutants.qnt \
  ClockAdvanceBeforeAdmission RefusedCatchUpLeavesHomeClockUnchanged --verify 4
```

```sh
WORTH_DST_TRACE_DIR=/tmp/worth-auth-itf cargo nextest run -j 4 \
  --manifest-path workspaces/worth-query/Cargo.toml \
  -p worth-query-court-decl-host-macros \
  -E 'test(seeded_clock_admission) | test(seeded_modal_authorization) | test(seeded_resource_admission)'
python3 tools/quint/run_quint.py trace specs/quint/auth/AuthorizationTrace.qnt \
  /tmp/worth-auth-itf/auth_*.itf.json
python3 specs/proof_mirror_check.py
```
