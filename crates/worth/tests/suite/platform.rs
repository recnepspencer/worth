use worth::platform::{self, signal};
use worth::prelude::*;

// Keep path checks separate so platform imports cannot satisfy a prelude bound.
const _: () = {
    #[expect(
        unused_imports,
        reason = "each public path must resolve for downstream crates"
    )]
    use worth::platform::{
        ActionDecl, ActionWrite, AllOpen, ApprovalFreshness, ApprovalRule, ApprovalSubject,
        ApprovalTrigger, BlobRef, BranchGateDecl, BranchPolicyDecl, CheckReads, Composes,
        ConflictKind, Contains, DisclosedField, Domain, Emits, EmittedEntity, Endpoint, ExecError,
        FieldDecl, FieldId, FieldMarker, FieldRef, FieldType, GateReads, GraphLaw, Index,
        InvariantScope, Naming, New, PageSpec, PairProducer, PendingRow, PersistentNameId, Prior,
        PublicationEdits, Query, RankedFootprint, RawIndexProbe, Record, RecordDecl, References,
        Relation, RelationDecl, RowScope, RowSelection, Rule, RuleBinding, RuleCheck, RuleDecl,
        SecretEnvelope, SelectedField, StoredRow, TableId, TopologicalRank, UnboundRelation,
        ValueKind, WorthAction, WorthBoundChangeRule, WorthBranchPolicy, WorthEntity, WorthGate,
        WorthIndex, WorthInvariant, WorthPairProducer, WorthPart, WorthQuestion, WorthRecord,
        WorthRelation, WorthRule, WorthSettledRow, Writes, WritesField, MAX_COLUMN_BYTES,
    };
};

#[derive(WorthEntity)]
#[worth(name = "model.vertex")]
pub struct Vertex {
    pub ordinal: u64,
}

#[test]
fn the_prelude_derives_and_bounds_the_same_entity() {
    fn declaration<E: WorthEntity>() -> platform::EntityDecl {
        E::ENTITY
    }
    assert_eq!(declaration::<Vertex>().name(), "model.vertex");
}

#[test]
fn the_column_codec_is_nameable_from_the_application() -> Result<(), DeclarationError> {
    let _: platform::TypeFingerprint = u64::FINGERPRINT;
    let _: fn(&u64, &mut platform::ColumnWriter) -> Result<(), worth::ops::ValueError> =
        u64::encode;
    let _: fn(&mut platform::ColumnReader<'_>) -> Result<u64, worth::ops::ValueError> = u64::decode;
    let encoded = platform::encode_atomic(&42_u64)?;
    assert_eq!(platform::decode_atomic::<u64>(&encoded)?, 42);
    Ok(())
}

#[test]
fn signal_completions_use_a_separate_batch() -> Result<(), Box<dyn std::error::Error>> {
    let _: Batch<crate::Orders> = Batch::default();
    let _: Option<signal::DeliveryCursor<u64>> = None;
    let mut graph = signal::EdgeGraph::<u64>::new();
    let request: signal::NodeId = graph
        .add_demanded(signal::Signal::request(signal::AsyncPolicy::once(), |_| {
            Ok(7)
        }))?;
    let report = graph.settle()?;
    let [signal::Command::Start {
        token, request: 7, ..
    }] = report.commands()
    else {
        return Err("expected one signal request".into());
    };
    let token: signal::CompletionToken = token.clone();
    let mut batch = signal::Batch::new();
    batch.complete(request, token, signal::Completion::Succeeded(8));
    graph.commit_and_settle(batch)?;
    let serving: Result<_, signal::Error> = graph.serving(request);
    assert!(matches!(serving?, signal::Serving::Ready(8)));
    Ok(())
}
