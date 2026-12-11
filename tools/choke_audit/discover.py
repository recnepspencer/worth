"""`--discover`: the advisory architectural X-ray, ranked and never gating.

Runs every analysis over the parsed workspace and renders the top `N` of
each as text or JSON. Every finding is a lead found by name, not a resolved
fact: read the cited lines before acting on one.
"""

from __future__ import annotations

import json

import discover_guards
import discover_host
import discover_vis
from refs import Index
from workspace import Workspace

SECTIONS = (
    ("visibility_tightening", "Visibility-tightening candidates (pub(crate) named in <= 1 other module)"),
    ("unwired_capability", "Unwired engine capability (lower-crate pub fn the facade never reaches)"),
    ("dummy_arguments", "Dummy constants passed to multi-argument engine APIs (host, relational)"),
    ("constant_stubs", "Constant-stub bodies (`Ok(true)`, `Ok(false)`, `true`, `false`)"),
    ("sink_fan_in", f"Module-level sink fan-in (internal fn called from >= {discover_vis.MIN_FAN_IN} other modules)"),
    ("deviant_guards", f"Deviant guard omissions (>= {discover_guards.MIN_CALLERS} callers, "
                       f">= {discover_guards.MIN_SUPPORT:.0%} guarded, one outlier)"),
)


def run(ws: Workspace) -> dict[str, list[dict]]:
    ix = Index(ws)
    return {
        "visibility_tightening": discover_vis.tightening(ix),
        "unwired_capability": discover_host.unwired(ix),
        "dummy_arguments": discover_host.dummy_args(ix),
        "constant_stubs": discover_host.stubs(ix),
        "sink_fan_in": discover_vis.fan_in(ix),
        "deviant_guards": discover_guards.deviants(ix),
    }


def line_of(key: str, r: dict) -> str:
    if key == "visibility_tightening":
        users = ", ".join(r["users"]) or "no other module"
        blocked = f"  [tighten together with: {', '.join(r['blocked_by'][:3])}]" if r["blocked_by"] else ""
        return f"{r['at']}  {r['kind']} `{r['item']}`: {r['from']} -> {r['to']}  (used by: {users}){blocked}"
    if key == "unwired_capability":
        outside = ", ".join(r["named_outside_crate_by"]) or "no other crate"
        return f"{r['at']}  `{r['fn']}` ({r['lines']} lines)  named by: {outside}"
    if key == "dummy_arguments":
        return (f"{r['at']}  `{r['call']}` in `{r['caller']}` passes {', '.join(r['dummies'])} "
                f"of {r['args']} args (defined in {', '.join(r['callee_crates'])})")
    if key == "constant_stubs":
        owner = f" (impl of `{r['trait']}`)" if r["trait"] else ""
        return f"{r['at']}  `{r['fn']}`{owner} always returns `{r['returns']}`"
    if key == "sink_fan_in":
        callers = "; ".join(r["callers"][:3]) + (" ..." if len(r["callers"]) > 3 else "")
        return (f"{r['at']}  `{r['sink']}` ({r['vis']}): {r['call_sites']} calls from {r['modules']} "
                f"modules, LCD {r['lcd']}  e.g. {callers}")
    return (f"{r['at']}  `{r['outlier']}` calls `{r['sink']}` without `{r['guard']}` "
            f"({r['support']} callers guard it, e.g. {', '.join(r['holders'][:2])})")


def render(results: dict[str, list[dict]], top: int, as_json: bool) -> str:
    if as_json:
        return json.dumps({"top": top, "totals": {k: len(v) for k, v in results.items()},
                           **{k: v[:top] for k, v in results.items()}}, indent=2)
    out = []
    for key, title in SECTIONS:
        rows = results[key]
        out.append(f"## {title}: {len(rows)} found" + (f", top {top}" if len(rows) > top else ""))
        out.extend(f"{n:3}. {line_of(key, r)}" for n, r in enumerate(rows[:top], 1))
        out.append("")
    out.append("choke_audit --discover: advisory leads by name, not resolved facts; read each cited line.")
    return "\n".join(out)
