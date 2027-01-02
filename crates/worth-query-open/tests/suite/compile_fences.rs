//! Batched compile-fence checks for `worth-query-host`.
//!
//! Every check-only `compile_fail` UI fixture lives in one `trybuild::TestCases`
//! without `.pass()` entries, so `trybuild` runs a single parallel
//! `cargo check --bins --keep-going` pass instead of dozens of serialized
//! manifests and full `cargo build` passes. The post-monomorphization
//! `const assert!` fixtures stay in `evolving_byte_uses`, where a building
//! control forces `cargo build`.

use worth_query_ops::OpsSessionExt;
mod checks;
pub(super) mod declared;
mod positive_controls;
mod reach;
#[test]
fn reach_accepts_its_declared_task_pair() {
    let _ = reach::lawful;
    let _ = reach::Other;
}
#[test]
fn checks_and_refusals_of_their_own_subject_and_type_compile() {
    let _ = checks::lawful;
    let _ = (checks::OtherLots, checks::WeightReason::NotWeighed);
}
mod reading_controls;
mod scoped_work;

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use worth_query_open::ProducerStop;

const SHARED_HELPER_UI_FILES: [&str; 1] = ["draft_group_read.rs"];

const BUILD_UI_FILES: [&str; 8] = [
    "summary_past_wire_bound.rs",
    "reduce_latest_movement.rs",
    "byte_uses_of_a_canonical_field.rs",
    "pinned_loan.rs",
    "display_turn.rs",
    "decode_a_zero_width_value.rs",
    "expect_an_evolving_field.rs",
    "group_by_an_evolving_key.rs",
];

const CHECK_ONLY_UI_FILES: [&str; 190] = [
    "undeclared_prepared_child.rs",
    "prepared_evidence.rs",
    "forge_redo_offer.rs",
    "redo_with_branch.rs",
    "batch_once_per.rs",
    "key_update.rs",
    "donor_key.rs",
    "unbroken_requires_follows.rs",
    "follows_requires_emission.rs",
    "read_cannot_write.rs",
    "read_undeclared_total.rs",
    "typed_probe_wrong_key.rs",
    "typed_record_wrong_key.rs",
    "typed_approval_wrong_plan_subject.rs",
    "typed_approval_wrong_case_subject.rs",
    "witnessed_field_cannot_call_exists.rs",
    "platform_record_authority.rs",
    "platform_grant_cannot_be_forged.rs",
    "immutable_approval.rs",
    "check_of_another_subject.rs",
    "output_of_another_entity.rs",
    "forged_producer_stop.rs",
    "refusal_of_another_producer.rs",
    "fold_wrong_audience.rs",
    "approval_declarations.rs",
    "review_output.rs",
    "approval_evidence.rs",
    "leaf_field_of_another_row.rs",
    "reduced_over_another_group.rs",
    "answer_authority.rs",
    "answer_subject.rs",
    "spatial_box_of_four_axes.rs",
    "summary_without_eq.rs",
    "producer_current_as_earlier.rs",
    "producer_earlier_as_current.rs",
    "producer_forged_capability.rs",
    "producer_helper_exceeds_set.rs",
    "producer_registration_doors.rs",
    "producer_undeclared_field.rs",
    "undeclared_foreign_field.rs",
    "producer_work_escape.rs",
    "producer_charge_unscoped.rs",
    "memo_without_job.rs",
    "ask_required_producer.rs",
    "ask_undeclared_child.rs",
    "question_of_another_recipe.rs",
    "confined_crosses_worker.rs",
    "undeclared_fold.rs",
    "diagnostics_without_home.rs",
    "producer_undeclared_history.rs",
    "producer_undeclared_name.rs",
    "producer_undeclared_output.rs",
    "producer_undeclared_probe.rs",
    "producer_undeclared_relation.rs",
    "undeclared_target.rs",
    "reference_gate_changed_scope.rs",
    "gate_bypass_with_builtin_ability.rs",
    "name_in_key.rs",
    "bare_name_field.rs",
    "named_without_on_broken.rs",
    "clear_required_name.rs",
    "name_in_blob.rs",
    "weak_name.rs",
    "unchecked_named_ref.rs",
    "wrong_within_owner.rs",
    "unbound_within.rs",
    "optional_within.rs",
    "name_in_aggregate.rs",
    "manual_display_deadline.rs",
    "structural_text_field.rs",
    "structural_text_alias.rs",
    "structural_stored_blob.rs",
    "structural_nested_text.rs",
    "structural_bytes.rs",
    "structural_manual_codec.rs",
    "structural_no_refs.rs",
    "structural_weak_ref.rs",
    "structural_unbound.rs",
    "structural_settled_ref.rs",
    "structural_repeated.rs",
    "label_reader_targets.rs",
    "label_reader_emits.rs",
    "label_key_part.rs",
    "key_without_life.rs",
    "emitted_ref_in_key.rs",
    "emit_without_key.rs",
    "local_key_target.rs",
    "link_of_bound_relation.rs",
    "relate_bound_relation.rs",
    "put_raw_id.rs",
    "reach_undeclared.rs",
    "reach_row_of_another_table.rs",
    "reach_must_use.rs",
    "shown_private.rs",
    "act_on_reviewed_action.rs",
    "act_reviewed_on_latest_action.rs",
    "forge_reviewed_head.rs",
    "offer_consumed.rs",
    "withdrawal_required.rs",
    "undo_without_head.rs",
    "undo_with_commit.rs",
    "loan_escape.rs",
    "meter_fields.rs",
    "job_ticket_clone.rs",
    "display_binding.rs",
    "job_without_stop.rs",
    "entry_without_lease.rs",
    "lease_cloned.rs",
    "forged_reads.rs",
    "projection_of_another_row.rs",
    "undeclared_memo_field.rs",
    "overlap_on_number.rs",
    "backup_archive.rs",
    "backup_audit.rs",
    "backup_restore.rs",
    "backup_session.rs",
    "backup_verified.rs",
    "bypass_home_writer.rs",
    "clear_required_field.rs",
    "component_undeclared_alias.rs",
    "cross_listed_kind.rs",
    "derived_field_directly_written.rs",
    "standing_directly_written.rs",
    "detail_not_supplied.rs",
    "draft_group_denied.rs",
    "edit_ordered.rs",
    "effect_clone.rs",
    "effect_construct.rs",
    "effect_ledger_fields.rs",
    "effect_spawn.rs",
    "escaped_budget.rs",
    "export_evidence.rs",
    "field_history_wrong_entity.rs",
    "field_patch_wrong_entity.rs",
    "forge_evidence.rs",
    "forge_publication.rs",
    "forge_review_conflicts.rs",
    "forge_clock_fields.rs",
    "forge_time.rs",
    "forged_chunk_frame.rs",
    "forged_settled_ref.rs",
    "forged_spill_ref.rs",
    "forged_stored_value.rs",
    "graph_read_wrong_endpoint.rs",
    "group_access.rs",
    "group_by_wrong_entity_field.rs",
    "memo_writer_doors.rs",
    "merge_choosers.rs",
    "merge_escape.rs",
    "merge_program.rs",
    "merge_raw.rs",
    "merge_after_land.rs",
    "merge_shared_choice.rs",
    "merge_detached.rs",
    "merge_writes.rs",
    "move_scope_undeclared_write_entity.rs",
    "no_direct_spill_access.rs",
    "pair_missing_witness.rs",
    "plain_probe_on_projection.rs",
    "probe_inside_pair.rs",
    "producer_field_wrong_entity.rs",
    "raw_scope_key.rs",
    "replica_writer.rs",
    "revert_handles.rs",
    "rewire_non_identifiable_relation.rs",
    "root_work_doors.rs",
    "session_schedule_posture.rs",
    "signed_handles.rs",
    "typed_split.rs",
    "unbounded_budget.rs",
    "undeclared_channel.rs",
    "undeclared_owned_record.rs",
    "expiring_record_requires_expiry.rs",
    "undeclared_rows.rs",
    "whole_read_of_a_gated_row.rs",
    "whole_program_operations.rs",
    "preview_part_clone.rs",
    "preview_part_escape.rs",
    "uncontained_part.rs",
    "part_registration.rs",
    "part_draft_alias.rs",
    "part_draft_custody.rs",
    "installed_action_only.rs",
    "action_returns_value.rs",
    "ephemeral_once_per.rs",
    "ephemeral_keyed.rs",
    "written_by_and_put_denied.rs",
    "written_by_disallowed_targets.rs",
    "undeclared_probe_and_draft_read.rs",
    "typed_key_and_entity_id_display.rs",
];

#[test]
fn compile_fences_enforce_facade_and_declaration_seals() {
    let ui_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/suite/ui");
    let discovered: BTreeSet<String> = fs::read_dir(&ui_dir)
        .unwrap()
        .filter_map(|entry| {
            let name = entry.unwrap().file_name().into_string().ok()?;
            name.ends_with(".rs").then_some(name)
        })
        .collect();
    let expected: BTreeSet<String> = CHECK_ONLY_UI_FILES
        .into_iter()
        .chain(BUILD_UI_FILES)
        .chain(SHARED_HELPER_UI_FILES)
        .map(str::to_owned)
        .collect();
    assert_eq!(
        discovered, expected,
        "every tests/suite/ui/*.rs file must be registered in compile_fences or evolving_byte_uses"
    );

    let cases = trybuild::TestCases::new();
    for file in CHECK_ONLY_UI_FILES {
        cases.compile_fail(format!("tests/suite/ui/{file}"));
    }
}

#[test]
fn history_journey_compiles() {
    let cases = trybuild::TestCases::new();
    cases.pass("tests/suite/compile_fences/history_journey.rs");
    cases.pass("tests/suite/compile_fences/action_returns_identity.rs");
}

mod addresses;

#[test]
fn authored_keys_pending_targets_and_free_relations_compile() {
    use addresses::*;
    use worth_query_decl::EntityRef;
    use worth_query_host::{Draft, Error};
    use worth_query_open::RowSet;
    fn publish(rows: &mut RowSet<Publish>, book: EntityRef<Book>) -> Result<(), ProducerStop> {
        let target = rows.target::<Page>(Number(book, 0))?;
        let page = rows.put(
            Number(book, 0),
            NewPage {
                next: target.into(),
            },
        )?;
        rows.put(Number(book, 1), NewNote { number: 1 })?;
        rows.link::<Related>(page.clone().into(), page.into())
    }
    fn relate(draft: &mut Draft<Books, Edit>, page: EntityRef<Page>) -> Result<(), Error> {
        draft.relate::<Related>(page, page)
    }
    let _ = (publish, relate);
}

#[path = "ui/parts/mod.rs"]
mod parts;

#[test]
fn part_actions_accept_only_their_declared_basis() {
    use parts::{App, Apply, Edit, Model};
    use worth_query_host::{Error, IdempotencyKey, Session};
    fn edit(app: &Session<App>, key: IdempotencyKey) -> Result<(), Error> {
        let session = app.part::<Model>();
        session.act(Edit {})?;
        let shown = session.durable_shown()?;
        session.execute(&session.plan((shown.head(), key, Apply {})).unwrap(), None)?;
        Ok(())
    }
    let _ = edit;
}

mod foreign_fields;

#[test]
fn foreign_fields_keep_distinct_permissions_and_manifest_entries() {
    use foreign_fields::{Adjust, Direct, Grouped, History, Linked, Split, Summary};
    use pick_parts::Definition;
    use worth_query_decl::lowering::{ActionWrite, Read, RowSelection, WorthAction, WorthReadSet};
    let a = Definition::ADDRESS.id();
    let b = Definition::KIND.id();
    let fields = [Read::Field(a), Read::Field(b)];
    assert_eq!(Grouped::READS, fields);
    assert_eq!(Split::READS, fields);
    assert_eq!(Direct::READS, fields);
    assert_eq!(Summary::FIELDS, [1, 0]);
    assert_eq!(
        Adjust::ACTION.written(),
        [ActionWrite::Field(a), ActionWrite::Field(b)]
    );
    assert_eq!(
        History::READS,
        [
            Read::Field(a),
            Read::Field(b),
            Read::Earlier(a),
            Read::Earlier(b),
            Read::Departing(a),
            Read::Departing(b),
        ]
    );
    assert!(
        matches!(Linked::READS, [Read::Linked(first), Read::Linked(second)]
        if first.field() == a && second.field() == b)
    );
}
