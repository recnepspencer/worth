"""Row, capability, address and host authority laws."""
from __future__ import annotations

import pathlib
import re

from v2_guard_syntax import Fn, angle_end, line_of, matching, sanitize, split_top
from v2_guard_rules import CORE, ROOT
from v2_guard_tree import Findings, per_file

# -- typed rows, sealed security structs and capability proofs ---------------
# Each rule runs on sanitized source, so prose and literals may name what code
# may not do. Rule A keeps worth-relational's positional row layouts inside
# its codec module; rule B keeps every security field of the designated
# structs, and every field of each `*StageSpec`/`*GateSpec`, named at each
# construction and destructuring, and bars those specs from `Default`; rule C keeps capability proofs minted
# by their issuer, at its own clock; rule D bans pointer-address identity,
# which a freed and reallocated object silently inherits.

RELATIONAL_SRC = ROOT / "crates/worth-relational/src"
ROW_CODEC = RELATIONAL_SRC / "rows/codec"
RAW_CELL = re.compile(r"\.cell\(\)\s*(?:\.get\s*\(|\[)")
SEALED_STRUCTS = ("GrantRow", "BranchSharingRow", "DirectoryRow", "FreshAuthProof")
# Lifecycle stage and gate specs are sealed by name: every field is named at
# every construction and destructuring, and none has a `Default` to hide one.
SEALED_SPEC = r"\w*(?:StageSpec|GateSpec)"
SEALED_NAME = re.compile(r"\b(" + "|".join(SEALED_STRUCTS) + "|" + SEALED_SPEC + r")\s*\{")
SPEC_DERIVE = re.compile(
    r"((?:#\s*\[[^\]]*\]\s*)*)(?:pub(?:\s*\([^)]*\))?\s+)?struct\s+(" + SEALED_SPEC + r")\b")
SPEC_DEFAULT_IMPL = re.compile(
    r"\bimpl\b[^{;]*?\bDefault\s+for\s+(?:\w+\s*::\s*)*(" + SEALED_SPEC + r")\b")
CAPABILITY = re.compile(r"^(?:(?:Result|Option)\s*<\s*)?(?:\w+\s*::\s*)*(\w+(?:Proof|Receipt|Token))\b")
BORROWED_TRAIT = re.compile(r"&\s*(?:'\w+\s+)?(?:mut\s+)?(?:impl|dyn)\b")
CALLER_CLOCK = re.compile(r":.*\b(?:Instant|Timestamp)\b", re.S)
ADDRESS_IDENTITY = re.compile(
    r"\b(?:Arc|Rc)\s*::\s*as_ptr\b|\bptr\s*::\s*(?:addr_eq|from_ref|from_mut)\b"
    r"|\b(?:Arc|Rc|Box)\s*::\s*into_raw\b|\baddr_of(?:_mut)?\s*!"
    r"|&\s*raw\s+(?:const|mut)\b|\bas\s+\*\s*(?:const|mut)\b")
# Existing uses, each pinned to its count. worth-ptree prints an address in
# `Debug` only, and never keys anything by it. Caches key by structure or an
# owned id, never by address, so no cache file is listed here.
ADDRESS_ALLOWED = {
    "crates/worth-ptree/src/store.rs": 1,
}


def impl_owners(code: str) -> list[tuple[int, int, str]]:
    """Every impl block's span and the type it implements for."""
    owners = []
    for m in re.finditer(r"\bimpl\b", code):
        k = m.end()
        while k < len(code) and code[k].isspace():
            k += 1
        if code.startswith("<", k):
            k = angle_end(code, k) + 1
        brace, semi = code.find("{", k), code.find(";", k)
        if brace < 0 or 0 <= semi < brace:
            continue
        target = re.split(r"\bfor\b", re.split(r"\bwhere\b", code[k:brace])[0])[-1]
        name = re.search(r"(\w+)\s*(?:<.*)?$", target.strip(), re.S)
        owners.append((brace, matching(code, brace), name.group(1) if name else ""))
    return owners


def check_raw_cells(guard: Guard) -> None:
    for src in (RELATIONAL_SRC, ROOT / "crates/worth-home/src"):
        check_raw_cells_in(guard, src)


def check_raw_cells_in(guard: Guard, src: pathlib.Path) -> None:
    for path in guard.tree.rust(src):
        if ROW_CODEC in path.parents:
            continue
        code = sanitize(guard.tree.read(path))
        for m in RAW_CELL.finditer(code):
            guard.error(f"{guard.rel(path)}:{line_of(code, m.start())}",
                        "raw positional system-row access (`.cell().get(` / `.cell()[`); "
                        "decode the typed row in worth-relational/src/rows/codec/")


@per_file
def check_sealed_structs(guard: Findings, code: str, rel: str) -> None:
    for m in SPEC_DERIVE.finditer(code):
        if re.search(r"\bderive\s*\([^)]*\bDefault\b", m.group(1)):
            guard.error(f"{rel}:{line_of(code, m.start(2))}",
                        f"`{m.group(2)}` must not implement `Default`; a defaulted field is a "
                        "decision no caller made")
    for m in SPEC_DEFAULT_IMPL.finditer(code):
        guard.error(f"{rel}:{line_of(code, m.start())}",
                    f"`{m.group(1)}` must not implement `Default`; a defaulted field is a "
                    "decision no caller made")
    for m in SEALED_NAME.finditer(code):
        before = code[max(0, m.start() - 48):m.start()]
        if re.search(r"(?:\b(?:struct|enum|impl|for|trait)|->)\s*$", before):
            continue
        brace = m.end() - 1
        if any(part.startswith("..") for part in split_top(code[brace + 1:matching(code, brace)])):
            guard.error(f"{rel}:{line_of(code, m.start())}",
                        f"`{m.group(1)} {{ .. }}` hides fields; name every field so a new "
                        "security field is a compile error here")


@per_file
def check_capabilities(guard: Findings, rel: str, code: str) -> None:
    owners = impl_owners(code)
    for m in re.finditer(r"\bpub\s+(?:(?:const|async|unsafe)\s+)*fn\s+(?P<name>\w+)", code):
        try:
            fn = Fn(code, m)
        except ValueError:
            continue
        close = matching(code, code.index("(", m.end()), "(", ")")
        end = fn.body[0] if fn.body else code.find(";", close)
        signature = re.split(r"\bwhere\b", code[close + 1:end])[0]
        if "->" not in signature:
            continue
        owner = next((ty for a, b, ty in owners if a < m.start() < b), "")
        returned = re.sub(r"\bSelf\b", owner, signature.split("->", 1)[1].strip())
        capability = CAPABILITY.match(returned)
        if not capability:
            continue
        where = f"{rel}:{line_of(code, m.start('name'))}"
        receiverless = len(fn.args) == len(fn.params)
        if receiverless and any(BORROWED_TRAIT.search(arg) for arg in fn.args):
            guard.error(where, f"`{fn.name}` mints `{capability.group(1)}` from a borrowed trait argument "
                               "without a receiver; mint it on its issuer's `&self`")
        if fn.name in ("issue", "mint") and any(CALLER_CLOCK.search(arg) for arg in fn.args):
            guard.error(where, f"`{fn.name}` mints `{capability.group(1)}` at a caller-supplied instant; "
                               "the issuer reads its own clock")


@per_file
def check_address_identity(guard: Findings, rel: str, code: str) -> None:
    found = [m.start() for m in ADDRESS_IDENTITY.finditer(code)]
    if len(found) <= ADDRESS_ALLOWED.get(rel, 0):
        return
    for offset in found:
        guard.error(f"{rel}:{line_of(code, offset)}",
                    "pointer-address identity is banned: a freed object's address names the next "
                    "one allocated there; key by content or an owned id")


def check_rows_and_capabilities(guard: Guard) -> None:
    check_raw_cells(guard)
    for crate in sorted((ROOT / "crates").iterdir()):
        if crate.name not in CORE or not (crate / "src").is_dir():
            continue
        for path in guard.tree.rust(crate / "src"):
            rel, code = guard.rel(path), sanitize(guard.tree.read(path))
            check_sealed_structs(guard, code, rel)
            check_capabilities(guard, rel, code)
            check_address_identity(guard, rel, code)


# -- the host keeps no second record of spine truth --------------------------
# Rule E: every durable host record space, including the closed registries
# maintained by the spine, is listed host metadata. None may shadow what the
# spine owns (authority, postures, keyed-run receipts, schedule owners,
# effects, reconciliation), which the spine keeps atomically with the rows
# it decides. Rules F and G (one read door, one write door, one disclosure
# authority) live in tools/v2_guard_doors.py.

HOST_SRC = ROOT / "crates/worth-query-host/src"
# Every `SPACE` item, whatever its type spelling; its initializer must be one
# plain string literal, so no macro or constant can hide the space it names.
HOST_RECORD_SPACE = re.compile(r"\b(?:const|static)\s+SPACE\b\s*:[^=;]*=\s*([^;]*);")
# In the closed registry, each string constant names a space. INDEX is
# a byte key within a space and is checked by the record codec instead.
REGISTRY = ROOT / "crates/worth-home/src/record_edit.rs"
REGISTRY_SPACE = re.compile(r"\b(?:const|static)\s+\w+\s*:\s*&\s*(?:'static\s+)?str\s*=\s*([^;]*);")
PLAIN_LITERAL = re.compile(r'"([^"\\]*)"')
HOST_METADATA: dict[str, str] = {
    "worth.host.history-line": "the history tree's named lines",
    "worth.host.bookmark": "bookmarks a user placed on history",
    "worth.host.history-boundary": "where a history line's retained steps begin",
    "worth.host.branch-label": "reverse lookup of the human name by branch id for consistent listing",
    "worth.host.branch-name": "a branch's human name; the spine names branches by id",
    "worth.host.blob-lease": "which principal started an upload; the store keeps the lease itself",
}
SHADOWED_TRUTH = re.compile(
    r"posture|authority|grant|principal|member|protect|receipt|keyed|schedul|owner|effect|reconcil")


def check_host_shadow_state(guard: Guard) -> None:
    sources = [
        *guard.tree.rust(ROOT / "crates/worth-query-runtime/src"),
        *guard.tree.rust(HOST_SRC),
        *guard.tree.rust(ROOT / "crates/worth-query-open/src"),
        *guard.tree.rust(ROOT / "crates/worth-query-ops/src"),
        *guard.tree.rust(ROOT / "crates/worth-query-settle/src"),
        REGISTRY,
    ]
    for path in sources:
        raw = guard.tree.read(path)
        code = sanitize(raw)
        pattern = REGISTRY_SPACE if path == REGISTRY else HOST_RECORD_SPACE
        for m in pattern.finditer(raw):
            if not code.startswith(("const", "static"), m.start()):
                continue
            where = f"{guard.rel(path)}:{line_of(code, m.start())}"
            literal = PLAIN_LITERAL.fullmatch(m.group(1).strip())
            if literal is None:
                guard.error(where, "a host record space must be one plain string literal, never a macro "
                            "or another constant, so the shadow-state check sees the space it names")
                continue
            space = literal.group(1)
            if SHADOWED_TRUTH.search(space):
                guard.error(where, f"host record `{space}` is durable host shadow state of what the spine owns "
                            "(authority, posture, receipts, schedule owners, effects); read it from worth-relational")
            elif space not in HOST_METADATA:
                guard.error(where, f"host record `{space}` is not listed application-level host metadata; "
                            "list it in HOST_METADATA with its reason, or keep the truth in worth-relational")
    for space in sorted(HOST_METADATA):
        if SHADOWED_TRUTH.search(space):
            guard.error("tools/v2_guard.py", f"HOST_METADATA lists `{space}`, which names spine-owned truth")
