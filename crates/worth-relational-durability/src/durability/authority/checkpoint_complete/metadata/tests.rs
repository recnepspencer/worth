//! Independent owned wire twins and actual retained owner lifetime.
use super::*;
use crate::durability::data::*;
use crate::durability::derived_index_artifacts::{
    CompleteIndexCheckpointView, DerivedIndexCheckpointArtifacts,
};
use crate::durability::log::native_checkpoint_codec::member_frame;
use contracts::history::data::commit_receipt::RelationalCommitReceipt;
use contracts::history::data::coordinates::{BranchId, CommitId};
use contracts::identity::data::primitives::{LineageId, PartitionId, VersionId};
use contracts::identity::data::record_ids::EntityId;
use contracts::lineage::data::artifacts::checkpoint_artifact::LineageCheckpointDigestBasis;
use contracts::lineage::data::events::{
    assemble_lineage_event_record, LineageEventKind, LineageEventRecordParts,
};
use contracts::lineage::data::graph::assemble_lineage_node;
use contracts::schema::data::SchemaVersionId;
use contracts::symbols::data::stored_text::StoredSymbolText;
use contracts::symbols::data::symbol_table_snapshot::SymbolTableSnapshot;
use contracts::symbols::data::Symbol;
use std::{alloc::Layout, sync::Arc};
use worth_execution::{
    CancellationSource, ExecutionMemoryReservation, ExecutionRequest, SerialMemoryBudget,
    SerialRequest,
};
use worth_relational_branch::internal_port::indexes::data::*;
use worth_relational_contracts::internal_port as contracts;
use worth_relational_indexes::internal_port::runtime::state::subsystems::indexing::checkpoint_image::issued_branches::IssuedBranchCarriage;
use worth_relational_storage::internal_port::storage::data::member_frame::MemberKind;
fn same_wire(left: &impl serde::Serialize, right: &impl serde::Serialize) {
    assert_eq!(
        rmp_serde::to_vec_named(left).unwrap(),
        rmp_serde::to_vec_named(right).unwrap()
    );
    assert_eq!(
        rmp_serde::to_vec(left).unwrap(),
        rmp_serde::to_vec(right).unwrap()
    );
    assert_eq!(
        serde_json::to_vec(left).unwrap(),
        serde_json::to_vec(right).unwrap()
    );
}
fn controller() -> u64 {
    let budget = SerialMemoryBudget::new(Some(1024 * 1024));
    let host = SerialRequest::from_memory(budget.clone(), CancellationSource::new().token(), None);
    let mut observed = None;
    ExecutionRequest::serial(&host)
        .run_native_with_checkpoint(|_| observed = Some(budget.charged_memory_bytes()))
        .unwrap();
    assert_eq!(budget.charged_memory_bytes(), 0);
    observed.unwrap()
}
#[test]
fn borrowed_dictionary_and_selection_cache_match_owned_wire_twins_and_members() {
    worth_relational_branch::internal_port::branch::root::capture::with_reconstruction_fixture_for_test(|fixture_lane| {
        let entries = vec![
            (Symbol(1), StoredSymbolText::from("first".to_owned())),
            (
                Symbol(513),
                StoredSymbolText::from("unicode-\u{03bb}".to_owned()),
            ),
        ];
        let old = SymbolTableSnapshot {
            entries: entries.clone(),
        };
        same_wire(
            &dictionary::view(entries.len(), || {
                entries.iter().map(|(symbol, text)| (*symbol, text))
            }),
            &old,
        );
        let branch = BranchId("main".to_owned());
        let generation = DerivedIndexGeneration {
            generation_id: DerivedIndexGenerationId(7),
            index_id: DerivedIndexId(2),
            source_commit_id: CommitId(11),
            source_branch_id: branch.clone(),
            applicability: DerivedIndexApplicability {
                branch_id: branch,
                version_id: VersionId(13),
                schema_version: SchemaVersionId(3),
            },
            status: DerivedIndexPublicationStatus::Published,
            entries: DerivedIndexEntries::EntityField(Default::default()),
        };
        let generations = [Arc::new(generation.clone())];
        // One selection sits beside an emitted root; the other root is not retained.
        let basis = |commit| IndexBasisCheckpoint {
            branch: generation.source_branch_id.clone(),
            commit: CommitId(commit),
            version: VersionId(commit + 2),
            schema: SchemaVersionId(3),
            empty: vec![DerivedIndexId(5)],
            bindings: vec![(DerivedIndexId(2), DerivedIndexGenerationId(7))],
        };
        let bases = [basis(11), basis(12)];
        let retained = |basis: &IndexBasisCheckpoint| basis.commit == CommitId(11);
        let definitions = Default::default();
        let carriage = IssuedBranchCarriage::new(&definitions, &|_| true);
        let twin = (
            DerivedIndexArtifacts::default(),
            Some(
                DerivedIndexCheckpointArtifacts::capture(
                    fixture_lane,
                    generations.to_vec(),
                    vec![bases[0].clone()],
                )
                .unwrap(),
            ),
            DerivedIndexCheckpointArtifacts::FORMAT_VERSION,
        );
        let budget = SerialMemoryBudget::new(Some(1024 * 1024));
        let host =
            SerialRequest::from_memory(budget.clone(), CancellationSource::new().token(), None);
        let request = ExecutionRequest::serial(&host);
        let checkpoint =
            CompleteIndexCheckpointView::capture(&generations, &carriage, &bases, &retained, &request)
                .unwrap();
        same_wire(&indexes::view(&checkpoint), &twin);
        let dictionary = encode_dictionary(
            entries.len(),
            || entries.iter().map(|(symbol, text)| (*symbol, text)),
            &request,
        )
        .unwrap();
        let old_dictionary = member_frame::encode(MemberKind::Symbols, &old).unwrap();
        assert_eq!(dictionary.0, old_dictionary.0);
        assert_eq!(dictionary.1.bytes(), old_dictionary.1);
        // This is the pure wire view; Complete emission requires an actual resolved owner.
        let cache = member_frame::encode_for_request(
            MemberKind::DerivedIndex,
            &indexes::view(&checkpoint),
            &request,
        )
        .unwrap();
        assert_eq!(
            cache.1.bytes(),
            member_frame::encode(MemberKind::DerivedIndex, &twin)
                .unwrap()
                .1
        );
        drop((dictionary, cache, checkpoint));
        assert_eq!(budget.charged_memory_bytes(), 0);
    })
}
#[test]
fn borrowed_lineage_rows_and_funded_routes_keep_original_wire() {
    let commit = RelationalCommitReceipt {
        commit_id: CommitId(4),
        version_id: VersionId(8),
        branch_id: BranchId("branch".to_owned()),
        parents: worth_relational_contracts::internal_port::history::data::receipt_parents::ReceiptParents::single(CommitId(1)),
    };
    let event = assemble_lineage_event_record(LineageEventRecordParts {
        event_id: 7,
        commit: commit.clone(),
        branch_id: commit.branch_id.clone(),
        kind: LineageEventKind::Create,
        sources: Vec::new(),
        targets: vec![LineageId(513)],
        subject: contracts::lineage::data::events::LineageSubject::Entity,
        name_birth: None,
        kept_name: None,
        relation_id: None,
        entity_id: None,
    });
    let borrowed = [OriginalLineageEvent {
        event: &event,
        publication_commit_id: CommitId(4),
    }];
    let old = [RelationalCheckpointLineageEventRow {
        event: Arc::new(event.clone()),
        publication_commit_id: CommitId(4),
    }];
    same_wire(&borrowed, &old);
    let nodes = [assemble_lineage_node(
        LineageId(513),
        EntityId::new(PartitionId::main(), 2, 1),
    )];
    let budget = SerialMemoryBudget::new(Some(1024 * 1024));
    let host = SerialRequest::from_memory(budget.clone(), CancellationSource::new().token(), None);
    let request = ExecutionRequest::serial(&host);
    let encoded = encode_lineage_events(&borrowed, &request).unwrap();
    assert_eq!(
        encoded.1.bytes(),
        member_frame::encode(MemberKind::LineageEvents, &old)
            .unwrap()
            .1
    );
    let mut directory = CheckpointLineageEventPages::allocate_for_request(1, &request).unwrap();
    directory
        .push(
            encoded.0,
            borrowed
                .iter()
                .map(|row| (row.event, row.publication_commit_id)),
            &request,
        )
        .unwrap();
    let directory = directory.seal();
    let legacy = RelationalCheckpointLineageEventPage::from_rows(encoded.0, &old).unwrap();
    assert_eq!(&directory[..], std::slice::from_ref(&legacy));
    same_wire(&directory, &vec![legacy]);
    let nodes_encoded = encode_lineage(&nodes, &request).unwrap();
    assert_eq!(
        nodes_encoded.1.bytes(),
        member_frame::encode(MemberKind::Lineage, &nodes).unwrap().1
    );
    let alias = directory.clone();
    drop(directory);
    drop((encoded, nodes_encoded));
    assert!(budget.charged_memory_bytes() > 0);
    drop(alias);
    assert_eq!(budget.charged_memory_bytes(), 0);
}
#[test]
fn lineage_basis_aliases_hold_the_exact_original_backing_until_last_drop() {
    struct IndependentBacking {
        _basis: LineageCheckpointDigestBasis,
        _memory: Option<ExecutionMemoryReservation>,
    }
    let count = 1024usize;
    let bill = (Layout::new::<[usize; 2]>()
        .extend(Layout::new::<IndependentBacking>())
        .unwrap()
        .0
        .pad_to_align()
        .size()
        + Layout::array::<u64>(count).unwrap().size()) as u64;
    let budget = SerialMemoryBudget::new(Some(1024 * 1024));
    let host = SerialRequest::from_memory(budget.clone(), CancellationSource::new().token(), None);
    let basis = CheckpointLineageBasis::from_original(
        3,
        count,
        5,
        count,
        (1..=count).map(|n| n as u64),
        &ExecutionRequest::serial(&host),
    )
    .unwrap();
    let legacy =
        LineageCheckpointDigestBasis::new(3, (1..=count).map(|n| n as u64).collect(), count, 5);
    same_wire(&basis, &legacy);
    assert_eq!(budget.charged_memory_bytes(), bill);
    let alias = basis.clone();
    drop(basis);
    assert_eq!(budget.charged_memory_bytes(), bill);
    assert_eq!(alias.ordinary_owned_copy(), legacy);
    drop(alias);
    assert_eq!(budget.charged_memory_bytes(), 0);
    let budget = SerialMemoryBudget::new(Some(controller() + bill - 1));
    let cancellation = CancellationSource::new();
    let host = SerialRequest::from_memory(budget.clone(), cancellation.token(), None);
    assert!(
        matches!(CheckpointLineageBasis::from_original(3,count,5,count,(1..=count).map(|n|n as u64),&ExecutionRequest::serial(&host)),
        Err(contracts::execution::denial_cause::RelationalExecutionDenialCause::PolicyMemoryExhausted {requested,admitted,ancestor:0}) if requested==bill && admitted==bill-1)
    );
    assert_eq!(budget.charged_memory_bytes(), 0);
    cancellation.cancel();
    assert!(matches!(
        CheckpointLineageBasis::from_original(
            0,
            0,
            0,
            0,
            std::iter::empty(),
            &ExecutionRequest::serial(&host)
        ),
        Err(contracts::execution::denial_cause::RelationalExecutionDenialCause::Cancelled)
    ));
    assert_eq!(budget.charged_memory_bytes(), 0);
}

#[test]
fn metadata_member_directories_preserve_dictionary_ranges_and_alias_custody() {
    use super::super::symbols::OriginalSymbolDictionary;
    use contracts::symbols::data::string_interner::StringInterner;
    use sha2::{Digest, Sha256};
    let mut original = StringInterner::default();
    for ordinal in 0..260 {
        original.intern(&format!("word-{ordinal}")).unwrap();
    }
    let budget = SerialMemoryBudget::new(Some(8 * 1024 * 1024));
    let host = SerialRequest::from_memory(budget.clone(), CancellationSource::new().token(), None);
    let request = ExecutionRequest::serial(&host);
    let dictionary = OriginalSymbolDictionary::capture(&original, &[], &request).unwrap();
    let lineage = capture_lineage(&[], None, &request).unwrap();
    let frozen = worth_relational_indexes::internal_port::runtime::state::subsystems::indexing::IndexingSubsystem::default()
        .checkpoint_inputs_for_request(&request)
        .unwrap();
    let original = crate::durability::authority::checkpoint_image::capture_frozen_indexes(
        crate::durability::derived_index_artifacts::FrozenIndexCheckpoint::new(frozen, None),
        &request,
    )
    .unwrap();
    let output = capture_metadata_members(
        &dictionary,
        &lineage,
        &original,
        &[],
        &|_| true,
        &|_: &IndexBasisCheckpoint| true,
        None,
        &request,
    )
    .unwrap();
    drop(original);
    let mut recovered = std::collections::BTreeMap::new();
    for page in &output.symbols {
        assert!(page.valid());
        let RelationalCheckpointMember::New { bytes, .. } =
            output.members.get(&page.member).unwrap()
        else {
            panic!("actual encoded member required")
        };
        let payload =
            member_frame::decode(bytes.bytes(), page.member, MemberKind::Symbols).unwrap();
        let snapshot: SymbolTableSnapshot = rmp_serde::from_slice(payload).unwrap();
        for (symbol, text) in snapshot.entries {
            assert!(page.contains(u64::from(symbol.0)));
            assert!(recovered.insert(symbol, text).is_none());
        }
    }
    assert_eq!(recovered.len(), dictionary.len());
    for (symbol, text) in dictionary.entries() {
        assert_eq!(recovered.get(&symbol), Some(text));
    }
    let mut spellings = std::collections::BTreeSet::new();
    for bucket in &output.symbol_buckets {
        for member in &bucket.pages {
            let RelationalCheckpointMember::New { bytes, .. } = output.members.get(member).unwrap()
            else {
                panic!("actual spelling member required")
            };
            let payload =
                member_frame::decode(bytes.bytes(), *member, MemberKind::Symbols).unwrap();
            let snapshot: SymbolTableSnapshot = rmp_serde::from_slice(payload).unwrap();
            for (symbol, text) in snapshot.entries {
                assert_eq!(Sha256::digest(text.as_str().as_bytes())[0], bucket.bucket);
                assert_eq!(recovered.get(&symbol), Some(&text));
                assert!(spellings.insert(symbol));
            }
        }
    }
    assert_eq!(spellings.len(), dictionary.len());
    let aliases = (output.symbols.clone(), output.symbol_buckets.clone());
    drop((output, lineage, dictionary));
    assert!(budget.charged_memory_bytes() > 0);
    drop(aliases);
    assert_eq!(budget.charged_memory_bytes(), 0);
}
mod prior_symbol_fixtures;

#[test]
fn dictionary_pages_carry_prior_cold_symbols_merge_new_and_fail_closed() {
    use super::super::symbols::OriginalSymbolDictionary;
    use prior_symbol_fixtures::*;
    let budget = SerialMemoryBudget::new(Some(8 * 1024 * 1024));
    let host = SerialRequest::from_memory(budget.clone(), CancellationSource::new().token(), None);
    let request = ExecutionRequest::serial(&host);
    let lineage = capture_lineage(&[], None, &request).unwrap();
    let frozen = worth_relational_indexes::internal_port::runtime::state::subsystems::indexing::IndexingSubsystem::default()
        .checkpoint_inputs_for_request(&request)
        .unwrap();
    let indexes = crate::durability::authority::checkpoint_image::capture_frozen_indexes(
        crate::durability::derived_index_artifacts::FrozenIndexCheckpoint::new(frozen, None),
        &request,
    )
    .unwrap();
    let (yes, all) = (&|_: &BranchId| true, &|_: &IndexBasisCheckpoint| true);
    verify_prior_symbol_carry_and_merge(|interner, prior| {
        let dict = OriginalSymbolDictionary::capture(interner, &[], &request)?;
        capture_metadata_members(&dict, &lineage, &indexes, &[], yes, all, prior, &request)
    });
    let base_interner = interner_with(None, &["alpha"]);
    let base_dict = OriginalSymbolDictionary::capture(&base_interner, &[], &request).unwrap();
    let base = capture_metadata_members(&base_dict, &lineage, &indexes, &[], yes, all, None, &request).unwrap();
    let prior = manifest_with_symbols(base.symbols.clone(), base.symbol_buckets.clone(), 2);
    let cancel = CancellationSource::new();
    cancel.cancel();
    let cancelled = SerialRequest::from_memory(budget.clone(), cancel.token(), None);
    assert!(matches!(
        capture_metadata_members(
            &base_dict,
            &lineage,
            &indexes,
            &[],
            yes,
            all,
            Some(&prior),
            &ExecutionRequest::serial(&cancelled),
        ),
        Err(Denial::Request(
            contracts::execution::denial_cause::RelationalExecutionDenialCause::Cancelled
        ))
    ));
    drop((prior, base, base_dict, indexes, lineage));
    assert_eq!(budget.charged_memory_bytes(), 0);
}
