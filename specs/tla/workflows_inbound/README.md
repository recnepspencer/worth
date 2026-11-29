# Workflow, inbound and ProductRef trace checks

Run the bounded models from the repository root with TLC 2.19 and Java 21.

    python tools/tla/run_tlc.py check specs/tla/workflows_inbound/WorkflowsInbound.tla 2
    python tools/tla/run_tlc.py check specs/tla/host_custody/ProductRefDurability.tla 2

Set `WORTH_DST_TRACE_DIR` to `target/p2-close-b-traces` and run the three
seeded journeys through the application build wrapper. That wrapper issues
the build identity used by the integration court's Directory Home.

    python scripts/application_build.py cargo test --locked --manifest-path workspaces/worth-query/Cargo.toml -p worth-query-court-decl-host-integration -p worth-query-court-decl-host-macros --test worth_query_court_decl_host_integration --test worth_query_court_decl_host_macros -- workflow_deadline_dst_latches_across_rollback_and_reopen inbound_completion_dst_preserves_one_canonical_domain_effect product_ref_dst_preserves_preview_custody_in_both_media

Replay each emitted witness through TLC.

    python tools/tla/run_tlc.py trace specs/tla/workflows_inbound/WorkflowsInboundTrace.tla target/p2-close-b-traces/workflow-deadline.ndjson
    python tools/tla/run_tlc.py trace specs/tla/workflows_inbound/WorkflowsInboundTrace.tla target/p2-close-b-traces/inbound-completion.ndjson
    python tools/tla/run_tlc.py trace specs/tla/host_custody/ProductRefDurabilityTrace.tla target/p2-close-b-traces/product-ref-memory.ndjson
    python tools/tla/run_tlc.py trace specs/tla/host_custody/ProductRefDurabilityTrace.tla target/p2-close-b-traces/product-ref-directory.ndjson

The workflow witness uses logical wall coordinates before and at the
deadline and observes the typed refusal and persisted workflow frontier.
Sample count is a model property. The Host clock also serves other work
within the Session call, so the witness records workflow outcomes. The inbound
witness observes the canonical terminal, duplicate acknowledgments,
and the domain edit count before and after a clean Directory reopen.

The ProductRef witness uses logical revisions for the common Memory and
Directory preview-advance, stale adoption, successful adoption and branch
retirement sequence. Directory additionally observes the issued reference
and checks that dropping the unclosed Home and reopening preserves the
acknowledged selection while discarding the abandoned preview selection.
Memory's World refuses graceful Home retirement while it owns the active
fork, so Home retirement is outside the shared sequence.
The bounded model abstracts storage as one durable head. Physical
publication cuts and candidate recovery belong to the World and Store
recovery courts.
