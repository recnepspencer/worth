Host-audience view over the production Query authority graph.

Start with the unified application facade:
- Open or reopen a persistent Home in one call via [`WorthQueryApplicationHome::open_directory`]
  with [`WorthQueryHomeConfig::desktop_default`], check [`WorthQueryApplicationHome::open_disposition`],
  and retire with [`WorthQueryApplicationHome::close`].
- Create a reusable session via [`WorthQueryApplicationHome::session`] (`home.session(me)`)
  with bounded defaults (`DEFAULT_HOST_EXECUTION_POLICY`) and run actions (`session.run(..)`),
  typed queries (`session.query(..)`), live subscriptions ([`WorthQueryTypedLiveSubscription`]),
  managed-index watches and readiness (`session.watch(..)`, `session.ensure_index_ready(..)`).
- Fork and adopt "what-if" branches ([`WorthQueryApplicationHome::fork_preview`],
  [`WorthQueryApplicationHome::adopt_preview`]). Audit reads are in [`audit`].
- Show any refusal to an end user with [`WorthQueryUserFacingRefusal`]
  (`denial.user_message()`), keeping `{denial:?}` for developer logs.

Use [`worth_query_actions!`] to share schema, context, namespace and scope
defaults for actions registered with the program. For example, `Retitle`
supplies `RetitleOp`, `RetitleBinding` and `RetitleDelivery` for registration.
After installation, call `session.run(Retitle { title })`.

Ordinary action owners retain the authentic installed runtime and complete installed action
beyond construction. Applications keep their own runtime handle for fresh requests; operation
keepalive grants no admission or cleanup. Bind initial workflow vocabulary before retaining
handles, and preserve runtime/spec/signing custody when configuration refuses.

Raw-part `from_untrusted*` archive decoders are sealed off this audience: each demands an
internal witness that neither this facade nor its declaration re-export names.

```compile_fail,E0432
use worth_query_host::facade::declaration::archive_decode_authority::ARCHIVE_DECODE;
```

```compile_fail,E0277
use worth_query_host::facade::application_installation::WorthQueryApplicationCheckpoint;
fn forge(bytes: Vec<u8>) -> WorthQueryApplicationCheckpoint {
    WorthQueryApplicationCheckpoint::from_untrusted_bytes(Default::default(), bytes)
}
```

Transported checkpoints readmit through `WorthQueryApplicationCheckpoint::readmit_transported`
under their capture origin; transports describe correction sources with typed coordinates:

```
use worth_query_host::facade::primary_graph::{
    BranchId, CommitId, RelationalCommitReceipt, VersionId,
    WorthQueryCorrectionSourceCoordinates, WorthQueryCorrectionSourceMember,
};
let coordinates = WorthQueryCorrectionSourceCoordinates::new(
    worth_foundational::WorldOwnerCoordinate::MemoryOnly { observation: 7 },
    19,
    RelationalCommitReceipt {
        commit_id: CommitId(23),
        version_id: VersionId(29),
        branch_id: BranchId("product:fork".into()),
        parents: Some(CommitId(17)).into(),
    },
    WorthQueryCorrectionSourceMember::Primary,
);
assert_eq!(coordinates.relational().commit_id, CommitId(23));
```

Program-output publication custody is deliberately absent from this facade;
the workspace boundary checker reserves its issuer to the publication owner.
Inbound completion has separate declaration, installed source, decoded
occurrence, and accepted receipt roles. Only the runtime can issue an
installed route or accepted receipt:

```compile_fail,E0451
use worth_query_host::facade::primary_graph::WorthQueryInboundVerifierHandle;
fn forge_source() -> WorthQueryInboundVerifierHandle {
    WorthQueryInboundVerifierHandle {
        runtime: panic!(), operation: String::new(), installed: panic!(),
    }
}
```

```compile_fail,E0451
use worth_query_host::facade::primary_graph::{
    WorthQueryInboundReceipt, WorthQueryInboundReceiptPosture,
};
fn forge_completion() -> WorthQueryInboundReceipt {
    WorthQueryInboundReceipt {
        message_identity: [0; 32], envelope_digest: [0; 32],
        posture: WorthQueryInboundReceiptPosture::Performed,
        pending_reason: None, requires_maintenance_cue: false,
    }
}
```

A product verifier may decode claims, but claims cannot stand in for an
owner-accepted completion:

```compile_fail,E0308
use worth_query_host::facade::primary_graph::{
    WorthQueryInboundOccurrenceClaims, WorthQueryInboundReceipt,
};
fn consume_completion(_: WorthQueryInboundReceipt) {}
fn cannot_complete_from_claims(claims: WorthQueryInboundOccurrenceClaims) {
    consume_completion(claims);
}
```

A receipt also cannot author a workflow wait. The wait requires the
declared effect binding selected by the workflow definition:

```compile_fail,E0308
use worth_query_host::facade::{
    declaration::{
        application_program::{
            ApplicationWorkflowDefinitionBuilder, ApplicationWorkflowInboundWait,
            ApplicationWorkflowNodeRef, ApplicationWorkflowOperationNode,
            ApplicationWorkflowSpec,
        },
        application_schema::ApplicationEffectMarkerIdentity,
    },
    primary_graph::WorthQueryInboundReceipt,
};
fn cannot_use_completion_as_wait_permit<Spec, Effect>(
    builder: &mut ApplicationWorkflowDefinitionBuilder<Spec>,
    origin: &ApplicationWorkflowNodeRef<Spec, ApplicationWorkflowOperationNode>,
    receipt: WorthQueryInboundReceipt,
) where Spec: ApplicationWorkflowSpec,
        Effect: ApplicationEffectMarkerIdentity<Spec::Schema> + 'static {
    let _ = builder.await_inbound::<Effect>(
        "await", origin, receipt, ApplicationWorkflowInboundWait::UntilInstanceDeadline,
    );
}
```

The corresponding public shapes remain usable without internal crates:

```
use worth_query_host::facade::{
    application_entry::WorthQueryApplicationInboundOccurrencesExt,
    declaration::{
        application_program::{
            ApplicationWorkflowAuthoringDenial, ApplicationWorkflowAwaitInboundNode,
            ApplicationWorkflowDefinitionBuilder, ApplicationWorkflowInboundWait,
            ApplicationWorkflowNodeRef, ApplicationWorkflowOperationNode,
            ApplicationWorkflowSpec,
        },
        application_schema::{
            ApplicationEffectMarkerIdentity, ApplicationInboundOccurrenceBinding,
        },
    },
    domain::ApplicationSchema,
    primary_graph::{
        WorthQueryInboundOccurrenceClaims, WorthQueryInboundReceipt,
        WorthQueryInboundVerifierHandle, WorthQueryPrimaryGraphApplicationRuntime,
    },
};
fn receive_from_installed_source<Schema: ApplicationSchema>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    source: &WorthQueryInboundVerifierHandle,
    bytes: &[u8],
    scope: &worth_query_host::facade::admission::authenticated_principal::WorthQueryRequestScope,
) -> Result<WorthQueryInboundReceipt, worth_query_host::facade::primary_graph::WorthQueryInboundAdmissionDenial> {
    runtime.inbound_occurrences().receive(source, bytes, scope).execute()
}
fn declared_wait<Spec, Effect>(
    builder: &mut ApplicationWorkflowDefinitionBuilder<Spec>,
    origin: &ApplicationWorkflowNodeRef<Spec, ApplicationWorkflowOperationNode>,
    binding: ApplicationInboundOccurrenceBinding<Effect>,
) -> Result<ApplicationWorkflowNodeRef<Spec, ApplicationWorkflowAwaitInboundNode>, ApplicationWorkflowAuthoringDenial>
where Spec: ApplicationWorkflowSpec,
      Effect: ApplicationEffectMarkerIdentity<Spec::Schema> + 'static {
    builder.await_inbound("await", origin, binding, ApplicationWorkflowInboundWait::UntilInstanceDeadline)
}
fn decoded_claims_are_data(_: WorthQueryInboundOccurrenceClaims) {}
```

The advanced path progresses through sealed phases. Neither authenticated
bytes nor owner correlation can execute a completion before finite custody:

```compile_fail,E0451
use worth_query_host::facade::{
    domain::ApplicationSchema,
    primary_graph::WorthQueryAuthenticatedInboundOccurrence,
};
fn forge_authenticated<'a, Schema: ApplicationSchema>() -> WorthQueryAuthenticatedInboundOccurrence<'a, Schema> {
    WorthQueryAuthenticatedInboundOccurrence {
        runtime: panic!(), operation: String::new(), installed: panic!(),
        envelope: &[], claims: panic!(),
    }
}
```

```compile_fail,E0451
use worth_query_host::facade::{
    domain::ApplicationSchema,
    primary_graph::WorthQueryAdmittedInboundOccurrence,
};
fn forge_admitted<'a, Schema: ApplicationSchema>() -> WorthQueryAdmittedInboundOccurrence<'a, Schema> {
    WorthQueryAdmittedInboundOccurrence {
        runtime: panic!(), envelope: &[], admission: panic!(),
    }
}
```

```compile_fail,E0599
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryRequestScope,
    domain::ApplicationSchema,
    primary_graph::WorthQueryAuthenticatedInboundOccurrence,
};
fn cannot_execute_authenticated<Schema: ApplicationSchema>(
    phase: WorthQueryAuthenticatedInboundOccurrence<'_, Schema>,
    scope: &WorthQueryRequestScope,
) {
    let _ = phase.execute(scope);
}
```

```compile_fail,E0599
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryRequestScope,
    domain::ApplicationSchema,
    primary_graph::WorthQueryCorrelatedInboundOccurrence,
};
fn cannot_execute_correlated<Schema: ApplicationSchema>(
    phase: WorthQueryCorrelatedInboundOccurrence<'_, Schema>,
    scope: &WorthQueryRequestScope,
) {
    let _ = phase.execute(scope);
}
```

The valid counterpart starts at the installed runtime and carries each
phase's result into the next operation:

```
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryRequestScope,
    domain::ApplicationSchema,
    primary_graph::{
        WorthQueryInboundAdmissionDenial, WorthQueryInboundReceipt,
        WorthQueryInboundVerifierHandle, WorthQueryPrimaryGraphApplicationRuntime,
    },
};
fn receive_in_phases<'a, Schema: ApplicationSchema>(
    runtime: &'a WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    source: &WorthQueryInboundVerifierHandle,
    bytes: &'a [u8],
    scope: &WorthQueryRequestScope,
) -> Result<WorthQueryInboundReceipt, WorthQueryInboundAdmissionDenial> {
    runtime.authenticate_inbound_occurrence(source, bytes)?
        .correlate()?.accept()?.execute(scope)
}
```
