r"""Full 4-edge transitive closure audit of the `worth-query-host` public surface.

Walks ALL FOUR edges of Rust's public API graph to fixed point using compiler-
resolved rustdoc JSON (with `--document-hidden-items --document-private-items`):

  Edge 1: Host's own public functions, inherent methods, and exported trait items.
  Edge 2: Public struct/tuple fields, enum variant payloads, and type aliases
          across all defining crates.
  Edge 3: Public inherent methods and associated constants on re-exported
          foreign types (closing R4-B1 — catching e.g. `MergePosture`,
          `SplitPosture`, `EffectDisposition`, or raw engine error types).
  Edge 4: Public items (methods, associated types, associated constants,
          supertrait bounds) of re-exported foreign traits.

Generate rustdoc JSON for Host, Decl, Runtime, Settle and lower crates:

    for name in query-host query-decl query-runtime query-settle macros expr authz exec \
                home id merge ptree relational schema signal store value; do
        RUSTC_BOOTSTRAP=1 cargo rustdoc -p worth-$name --lib -- \
            -Z unstable-options --output-format json \
            --document-hidden-items --document-private-items
    done
    python3 -B tools/query_host_surface.py "${CARGO_TARGET_DIR:-target}/doc"
"""
from __future__ import annotations

import argparse
import collections
import json
import os
from pathlib import Path

STD_PREFIXES = ("std::", "core::", "alloc::")

# Explicit reviewed exemption list for engine-only inherent/trait methods and
# third-party/spine generic bounds on re-exported foreign types that userland
# never calls or names directly (lower-crate error returns on re-exported
# spine/exec/store/signal/id handles, internal codec/custody/wiring helpers,
# and KMS implementer methods). Every entry is scoped to an exact
# `(type, member)` or `(type, generics)` key.
FOREIGN_METHOD_EXEMPTIONS: dict[str, set[str]] = {
    # Made is sealed. Exporting its private supertrait would let an app
    # authorize arbitrary action results. Keep all its public bounds audited.
    "worth_query_decl::made::Made": {"worth_query_decl::made::sealed::Sealed"},
    # Internal conversions and storage codecs, never caller-facing results.
    "worth_query_runtime::core::log::CommitRecord::of": {"worth_relational::view::commit_meta::DisclosedCommit"},
    "worth_relational::readings::recorded::RecordedRead::encode": {"worth_relational::error::Error"},
    # Only the memo and live runtimes construct comparison views, persisted
    # witnesses and route footprints. The recorded data itself stays audited.
    "worth_relational::readings::recorded::RecordedReads::can_compare": {"worth_relational::view::ReadView"},
    "worth_relational::readings::recorded::RecordedReads::evidence": {
        "worth_relational::memo::stored::MemoWitness", "worth_relational::error::Error",
    },
    "worth_relational::readings::recorded::page::PageRoutes::recording": {
        "worth_relational::view::footprint::WatchFootprint",
    },
    "worth_relational::readings::recorded::page::PageRoutes::still_covers": {
        "worth_relational::view::ReadView",
    },
    "worth_relational::readings::recorded::page::PageRoutes::unchanged": {
        "worth_relational::view::ReadView", "worth_relational::error::Error",
    },
    "worth_relational::readings::recorded::page::PageRoutes::watch": {
        "worth_relational::view::ReadView", "worth_relational::view::footprint::WatchFootprint",
        "worth_relational::error::Error",
    },
    # Third-party zeroization bound on `RevealedSecret<T: zeroize::Zeroize>`.
    "worth_value::secrets::custody::RevealedSecret::generics": {"zeroize::Zeroize"},
    "worth_value::secrets::custody::RevealedSecret::expose": {"zeroize::Zeroize"},
    # Lower-crate error returns & engine-only inherent methods on re-exported foreign handles.
    "worth_authz::facts::grant::Grant::effect": {"worth_authz::facts::grant::GrantEffect"},
    "worth_authz::facts::grant::Grant::parts": {"worth_authz::facts::grant::GrantParts"},
    "worth_authz::facts::grant::Grant::from_parts": {"worth_authz::facts::grant::GrantParts"},
    "worth_authz::reauth::proof::FreshAuthProof::issued_by": {"worth_authz::reauth::issuer::FreshAuthIssuer"},
    "worth_exec::cancellation::CancellationToken::stopped": {"worth_exec::error::Error"},
    "worth_exec::work::Work::charge": {"worth_exec::error::Error"},
    "worth_exec::work::Work::charge_recorded": {"worth_exec::error::Error", "worth_exec::work::replay::MeasuredCost"},
    "worth_exec::work::Work::check_stop": {"worth_exec::error::Error"},
    "worth_exec::work::Work::checkpoint": {"worth_exec::error::Error"},
    "worth_exec::work::Work::exceeded": {"worth_exec::error::Error"},
    "worth_exec::work::Work::first_stop": {"worth_exec::error::Error"},
    "worth_exec::work::Work::lend": {
        "worth_exec::error::Error",
        "worth_exec::work::Loan",
        "worth_exec::work::Reading",
    },
    "worth_exec::work::Work::map_ordered": {"worth_exec::error::Error"},
    "worth_exec::work::Work::map_ordered_checked": {"worth_exec::error::Error"},
    "worth_exec::work::Work::measure": {"worth_exec::error::Error", "worth_exec::work::replay::MeasuredCost"},
    "worth_exec::work::Work::narrow": {"worth_exec::error::Error"},
    "worth_exec::work::Work::nested": {"worth_exec::error::Error"},
    "worth_exec::work::Work::on_fresh_stack": {"worth_exec::error::Error"},
    "worth_exec::work::Work::policy": {"worth_exec::budget::ExecutionRequestPolicy"},
    "worth_exec::work::Work::record_cost": {"worth_exec::work::replay::CostRecord"},
    "worth_exec::work::Work::reduce": {"worth_exec::error::Error"},
    "worth_exec::work::Work::refusals": {"worth_exec::refusals::Refusals"},
    "worth_exec::work::Work::replay_cost": {"worth_exec::error::Error", "worth_exec::work::replay::CostRecord"},
    "worth_exec::work::Work::reporting": {"worth_exec::helping::HelperThreads"},
    "worth_exec::work::Work::require_running": {"worth_exec::error::Error"},
    "worth_exec::work::Work::run_admitted": {"worth_exec::error::Error"},
    "worth_exec::work::Work::speculate_ordered_waves": {"worth_exec::error::Error"},
    "worth_home::home_records::RecordKey::from_row": {"worth_relational::rows::key::RowKey"},
    "worth_home::home_records::RecordKey::row_key": {"worth_relational::rows::key::RowKey"},
    "worth_home::proposal::ApprovalProposal::action": {"worth_relational::approval::case::CaseReview"},
    "worth_home::proposal::ApprovalProposal::subject": {"worth_authz::governance::subject::ApprovalSubject"},
    "worth_home::proposal::ApprovalProposal::entity_readiness": {
        "worth_relational::error::Error",
        "worth_relational::view::ReadView",
    },
    "worth_home::proposal::ApprovalProposal::with_case": {"worth_relational::approval::case::CaseReview"},
    "worth_home::publish::cut::Receipt::stages": {"worth_relational::commit::stages::CommitStage"},
    "worth_home::uploads::BlobUpload::abort": {"worth_relational::error::Error"},
    "worth_home::uploads::BlobUpload::commit": {"worth_relational::error::Error"},
    "worth_home::uploads::BlobUpload::flush": {"worth_relational::error::Error"},
    "worth_home::uploads::BlobUpload::prepare_commit": {"worth_relational::error::Error"},
    "worth_home::uploads::BlobUpload::push": {"worth_relational::error::Error"},
    "worth_id::stamp::Stamp::epoch": {"worth_id::stamp::RecoveryEpoch"},
    "worth_id::stamp::Stamp::first_of_next_epoch": {"worth_id::error::Error"},
    "worth_id::stamp::Stamp::new": {"worth_id::stamp::RecoveryEpoch"},
    "worth_id::stamp::Stamp::next_commit": {"worth_id::error::Error"},
    "worth_relational::commit::blobs::StagedBlobId::expiry_of": {"worth_relational::rows::key::RowKey"},
    "worth_relational::commit::blobs::StagedBlobId::held": {
        "worth_relational::error::Error",
        "worth_relational::rows::cell::StoredCell",
        "worth_relational::rows::codec::home::CustodyRow",
    },
    "worth_relational::commit::blobs::StagedBlobId::key": {"worth_relational::rows::key::RowKey"},
    "worth_relational::commit::blobs::StagedBlobId::lease": {"worth_store::blob::LeaseId"},
    "worth_relational::commit::blobs::StagedBlobId::new": {"worth_store::blob::LeaseId"},
    "worth_relational::effects::record::EffectRecord::disposition": {"worth_relational::rows::codec::effect::EffectDisposition"},
    "worth_relational::effects::record::EffectRecord::intent": {"worth_relational::effects::record::EffectIntent"},
    "worth_relational::effects::record::EffectRecord::origin_incarnation": {"worth_id::stamp::HomeIncarnation"},
    "worth_relational::effects::record::EffectRecord::replayed": {
        "worth_relational::effects::record::ReplayEffects",
        "worth_relational::error::Error",
    },
    "worth_relational::effects::record::EffectRecord::require_reportable": {"worth_relational::error::Error"},
    "worth_relational::effects::record::EffectRecord::retained_input": {"worth_relational::rows::codec::effect::EffectInput"},
    "worth_relational::effects::record::EffectRecord::state": {"worth_relational::effects::record::EffectState"},
    "worth_relational::git::branch_ref::BranchHead::from_wire": {"worth_relational::git::branch_ref::HeadWire"},
    "worth_relational::git::branch_ref::BranchHead::to_wire": {
        "worth_relational::error::Error",
        "worth_relational::git::branch_ref::HeadWire",
    },
    "worth_relational::rows::codec::lease::LeaseState::decode": {
        "worth_relational::error::Error",
        "worth_relational::rows::cell::StoredCell",
    },
    "worth_relational::schema::producer_reads::refusal::Refusal::encode": {
        "worth_relational::schema::producer_reads::refusal::ProducerStop",
    },
    "worth_schema::naming::SplitLabel::into_key": {"worth_schema::naming::SplitKey"},
    "worth_schema::naming::SplitLabel::key": {"worth_schema::naming::SplitKey"},
    "worth_signal::delivery::shared::DeliveryCursor::changed": {"worth_signal::error::Error"},
    "worth_signal::delivery::shared::DeliveryCursor::listen": {"worth_signal::error::Error"},
    "worth_signal::delivery::shared::DeliveryCursor::poll": {"worth_signal::error::Error"},
    "worth_store::blob::reader::BlobReader::into_pin": {"worth_store::blob::reader::BlobPin"},
    "worth_store::blob::reader::BlobReader::read_some": {"worth_store::error::Error"},
    "worth_store::blob::reader::BlobReader::visit_chunks": {"worth_store::error::Error"},
    # KMS implementer methods (apps pass `Arc<dyn KeyProvider>` from `worth-query-open`).
    "worth_value::secrets::key_provider::KeyProvider::payload_suite": {
        "worth_value::secrets::cipher_suite::CipherSuite",
    },
    "worth_value::secrets::key_provider::KeyProvider::unwrap_key": {
        "worth_value::secrets::key_provider::DataKey",
    },
    "worth_value::secrets::key_provider::KeyProvider::wrap_key": {
        "worth_value::secrets::key_provider::DataKey",
    },
}


def iter_path_ids(node):
    """Yield every resolved path id inside nested generics, sigs, and bounds."""
    if isinstance(node, dict):
        if "id" in node and "path" in node:
            yield node["id"]
        for value in node.values():
            yield from iter_path_ids(value)
    elif isinstance(node, (list, tuple)):
        for value in node:
            yield from iter_path_ids(value)


class Surface:
    def __init__(self, doc: dict):
        self.index = doc["index"]
        self.paths = doc["paths"]
        self.definitions: dict[str, dict] = {
            self.path(key): self.item(key)
            for key, info in self.paths.items()
            if info["crate_id"] == 0 and key in self.index
        }
        self.exports: dict[str, set[str]] = collections.defaultdict(set)
        self._collect_exports(doc["root"], include_lowering=(self.item(doc["root"]).get("name") == "worth_query_decl"))

    def _collect_exports(self, mod_id, *, include_lowering: bool = False):
        for key in self.item(mod_id)["inner"]["module"]["items"]:
            item = self.item(key)
            if item["visibility"] != "public":
                continue
            if include_lowering and item.get("name") in ("lowering", "__macro") and "module" in item["inner"]:
                self._collect_exports(key, include_lowering=False)
                continue
            use = item["inner"].get("use", item)
            if str(use["id"]) not in self.paths:
                continue
            self.exports[self.path(use["id"])].add(use["name"])

    def item(self, key) -> dict:
        return self.index[str(key)]

    def path(self, key) -> str:
        return "::".join(self.paths[str(key)]["path"])

    def required_paths(self, data, decl: Surface):
        for key in iter_path_ids(data):
            key_s = str(key)
            if key_s not in self.paths:
                continue
            path = self.path(key_s)
            if not path.startswith(STD_PREFIXES) and path not in decl.exports:
                yield path

    def fields(self, kind, variant=None):
        if isinstance(kind, str):  # unit struct or plain enum variant
            return
        if "tuple" in kind:
            keys = kind["tuple"]
        else:
            fields = kind["plain"] if variant is None else kind["struct"]
            if fields["has_stripped_fields"]:
                raise ValueError("regenerate rustdoc JSON with private and hidden items")
            keys = fields["fields"]
        for position, key in enumerate(keys):
            if key is None:
                raise ValueError(
                    "stripped tuple field, regenerate rustdoc JSON with private items"
                )
            field = self.item(key)
            if variant is None and field["visibility"] != "public":
                continue
            name = field["name"] or str(position)
            label = f"{variant}.{name}" if variant else name
            yield label, field["inner"]["struct_field"]

    def payloads(self, item: dict):
        """Edge 2: public struct/tuple fields, enum payloads, type aliases, generics."""
        inner = item["inner"]
        if "struct" in inner:
            yield "generics", inner["struct"].get("generics", {})
            yield from self.fields(inner["struct"]["kind"])
        elif "enum" in inner:
            if inner["enum"]["has_stripped_variants"]:
                raise ValueError(
                    "stripped enum variants, regenerate rustdoc JSON with hidden items"
                )
            yield "generics", inner["enum"].get("generics", {})
            for key in inner["enum"]["variants"]:
                variant = self.item(key)
                yield from self.fields(variant["inner"]["variant"]["kind"], variant["name"])
        elif "type_alias" in inner:
            yield "generics", inner["type_alias"].get("generics", {})
            yield "alias", inner["type_alias"]["type"]

    def foreign_inherent_items(self, path: str, item: dict):
        """Edge 3: public inherent methods & associated consts on a foreign type."""
        inner = item["inner"]
        impl_ids = []
        if "struct" in inner:
            impl_ids = inner["struct"].get("impls", [])
        elif "enum" in inner:
            impl_ids = inner["enum"].get("impls", [])
        for impl_id in impl_ids:
            impl_item = self.index.get(str(impl_id))
            if not impl_item or "impl" not in impl_item["inner"]:
                continue
            body = impl_item["inner"]["impl"]
            if body.get("trait") is not None:
                continue
            for member_id in body.get("items", []):
                member = self.index.get(str(member_id))
                if not member or member["visibility"] != "public":
                    continue
                m_inner = member["inner"]
                m_name = member.get("name", "")
                if "function" in m_inner:
                    fn = m_inner["function"]
                    yield m_name, "input", fn["sig"]["inputs"]
                    yield m_name, "return", fn["sig"]["output"]
                    yield m_name, "bound", [body.get("generics", {}), fn.get("generics", {})]
                elif "assoc_const" in m_inner:
                    yield m_name, "const", m_inner["assoc_const"].get("type")

    def foreign_trait_items(self, path: str, item: dict):
        """Edge 4: public items, supertrait bounds, and generics of a foreign trait."""
        inner = item["inner"]
        if "trait" not in inner:
            return
        tr = inner["trait"]
        yield "", "bound", [tr.get("bounds", []), tr.get("generics", {})]
        for member_id in tr.get("items", []):
            member = self.index.get(str(member_id))
            if not member:
                continue
            m_inner = member["inner"]
            m_name = member.get("name", "")
            if "function" in m_inner:
                fn = m_inner["function"]
                yield m_name, "input", fn["sig"]["inputs"]
                yield m_name, "return", fn["sig"]["output"]
                yield m_name, "bound", fn.get("generics", {})
            elif "assoc_type" in m_inner:
                yield m_name, "assoc_type", [
                    m_inner["assoc_type"].get("bounds", []),
                    m_inner["assoc_type"].get("type"),
                ]
            elif "assoc_const" in m_inner:
                yield m_name, "assoc_const", m_inner["assoc_const"].get("type")

    def host_methods(self):
        """Edge 1: Host's own public functions, inherent methods, and exported trait methods."""
        for owner in self.index.values():
            if owner["crate_id"] != 0:
                continue
            inner = owner["inner"]
            if "impl" in inner and inner["impl"]["trait"] is None:
                body = inner["impl"]
                for_ty = body["for"]
                if "resolved_path" not in for_ty:
                    continue
                receiver = self.index.get(str(for_ty["resolved_path"]["id"]))
                if not receiver or receiver["visibility"] != "public":
                    continue
                for key in body["items"]:
                    method = self.item(key)
                    if method["visibility"] == "public" and "function" in method["inner"]:
                        yield receiver["name"], method, body["generics"]
            elif "trait" in inner and str(owner["id"]) in self.paths:
                if self.path(owner["id"]) in self.exports:
                    for key in inner["trait"]["items"]:
                        method = self.item(key)
                        if "function" in method["inner"]:
                            yield owner["name"], method, inner["trait"]["generics"]
            elif "function" in inner and str(owner["id"]) in self.paths:
                if self.path(owner["id"]) in self.exports:
                    yield "", owner, {}


def load(directory: Path, crate: str) -> Surface:
    file = directory / f"{crate}.json"
    if not file.is_file():
        raise ValueError(f"missing {file}, generate JSON for {crate.replace('_', '-')}")
    doc = json.loads(file.read_text())
    if not doc["includes_private"]:
        raise ValueError(f"{file} must include private items")
    return Surface(doc)


def is_exempt(path: str, member: str, target: str, exemptions: dict[str, set[str]]) -> bool:
    key = f"{path}::{member}" if member else path
    return target in exemptions.get(key, ()) or "*" in exemptions.get(key, ())


def audit(
    directory: Path,
    host: Surface,
    decl: Surface,
    *,
    docs: dict[str, Surface] | None = None,
    exemptions: dict[str, set[str]] | None = None,
):
    uses: dict[str, set[str]] = collections.defaultdict(set)
    functions: list[str] = []
    exemptions = FOREIGN_METHOD_EXEMPTIONS if exemptions is None else exemptions

    # Edge 1: Host's own public functions, inherent methods, and trait methods.
    for owner, item, generics in host.host_methods():
        name = f"{owner}::{item['name']}" if owner else item["name"]
        fn = item["inner"]["function"]
        functions.append(name)
        for position, data in (
            ("input", fn["sig"]["inputs"]),
            ("return", fn["sig"]["output"]),
            ("bound", [generics, fn["generics"]]),
        ):
            for target in host.required_paths(data, decl):
                uses[target].add(f"{name} ({position})")

    direct = len(uses)
    loaded = dict(docs) if docs is not None else {}
    loaded.setdefault("worth_query_host", host)
    loaded.setdefault("worth_query_decl", decl)

    # Fixed-point closure over Edges 2, 3, and 4 across all reachable paths
    # (seeded with both Host exports and Edge-1 targets).
    pending = list(host.exports.keys() | uses.keys())
    visited: set[str] = set()
    foreign_methods = 0

    while pending:
        path = pending.pop()
        if path in visited:
            continue
        visited.add(path)
        crate = path.split("::", 1)[0]
        if crate not in loaded:
            loaded[crate] = load(directory, crate)
        doc = loaded[crate]
        if path not in doc.definitions:
            raise ValueError(f"no definition for {path}, regenerate the rustdoc JSON")
        defn = doc.definitions[path]

        # Edge 2: payloads (public fields, enum variants, type aliases, generics).
        for label, data in doc.payloads(defn):
            for target in doc.required_paths(data, decl):
                if target == path or is_exempt(path, label, target, exemptions):
                    continue
                uses[target].add(f"{path}::{label} (payload)")
                pending.append(target)

        # Edge 3 & Edge 4: inherent methods on re-exported foreign types and
        # items of re-exported foreign traits. (Host's own types/traits were
        # already walked in Edge 1.)
        if crate != "worth_query_host" and path in host.exports:
            seen_m: set[str] = set()
            for m_name, kind, data in doc.foreign_inherent_items(path, defn):
                if m_name and kind == "input":
                    seen_m.add(m_name)
                for target in doc.required_paths(data, decl):
                    if target == path or is_exempt(path, m_name, target, exemptions):
                        continue
                    uses[target].add(f"{path}::{m_name} (foreign-inherent-{kind})")
                    pending.append(target)
            foreign_methods += len(seen_m)

            for m_name, kind, data in doc.foreign_trait_items(path, defn):
                for target in doc.required_paths(data, decl):
                    if target == path or is_exempt(path, m_name, target, exemptions):
                        continue
                    label = f"{path}::{m_name}" if m_name else path
                    uses[target].add(f"{label} (foreign-trait-{kind})")
                    pending.append(target)

    return functions, foreign_methods, direct, uses


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("doc", nargs="?", type=Path,
                        default=Path(os.environ.get("CARGO_TARGET_DIR", "target")) / "doc")
    parser.add_argument("--inventory", action="store_true")
    parser.add_argument("--max-exports", type=int, default=None)
    parser.add_argument("--max-methods", type=int, default=None)
    args = parser.parse_args()
    try:
        host = load(args.doc, "worth_query_host")
        decl = load(args.doc, "worth_query_decl")
        functions, foreign_methods, direct, uses = audit(args.doc, host, decl)
    except ValueError as exc:
        parser.error(str(exc))
    missing = uses.keys() - host.exports.keys()
    export_count = sum(len(names) for names in host.exports.values())
    print(
        f"{export_count} root exports, {len(functions)} host methods "
        f"(+{foreign_methods} re-exported foreign inherent methods), "
        f"{direct} Edge-1 signature paths, {len(uses)} 4-edge closure paths "
        f"outside Decl and std, {len(missing)} missing"
    )
    if args.inventory:
        for path, names in sorted(host.exports.items()):
            print(", ".join(sorted(names)), path, "<-", ", ".join(sorted(uses.get(path, ()))))
    for path in sorted(missing):
        print("missing", path, "<-", ", ".join(sorted(uses[path])))
    failed = bool(missing)
    if args.max_exports is not None and export_count > args.max_exports:
        print(f"export count {export_count} exceeds cap {args.max_exports}")
        failed = True
    if args.max_methods is not None and len(functions) > args.max_methods:
        print(f"method count {len(functions)} exceeds cap {args.max_methods}")
        failed = True
    return int(failed)


if __name__ == "__main__":
    raise SystemExit(main())
