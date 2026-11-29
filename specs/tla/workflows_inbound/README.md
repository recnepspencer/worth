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

The workflow witness derives the logical wall coordinate from the installed
clock and the latch from the workflow frontier. It also checks the typed
refusal and that the history is empty after the attempt and reopen.
Sample count is a model property. The Host clock also serves other work
within the Session call, so the witness records workflow outcomes. The inbound
witness observes the canonical terminal, duplicate acknowledgments,
and the domain edit count before and after a clean Directory reopen.

The ProductRef witness maps observed selected commit ordinals to logical
revisions in publication order. Fork rows also observe the permit's source.
Branch close rows identify the replaced branch's observed revision and use
the close receipt or refusal to distinguish the two outcomes.

The ProductRef model stages an integration before flushing and acknowledging
it. Restart before the flush can roll the staged head back to the durable
head. An acknowledged integration expands to both transitions in the
trace checker. The Rust court observes the API acknowledgement and, on
Directory, the recovered reference after an unclean drop and reopen.
Physical publication cuts and candidate recovery belong to the World and
Store recovery courts. BranchRetirementAtMostOnce counts successful closes
of a replaced branch.

The shared trace covers preview and branch operations. The Memory court
also checks that graceful Home retirement reports unresolved World custody
for the active fork. The Directory court checks that the acknowledged
selection survives reopen while the abandoned preview selection is lost.
