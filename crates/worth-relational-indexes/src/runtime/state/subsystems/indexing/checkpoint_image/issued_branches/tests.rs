//! Writer carriage over a checkpoint roster that no longer issues a deleted fork.
use super::*;
use crate::contracts::history::data::coordinates::CommitId;
use crate::contracts::identity::data::primitives::VersionId;
use crate::contracts::indexes::data::definition::{
    DerivedIndexDefinition, DerivedIndexGenerationId, DerivedIndexId, DerivedIndexKind,
};
use crate::contracts::indexes::data::publication_posture::{
    DerivedIndexApplicability, DerivedIndexPublicationStatus,
};
use crate::contracts::schema::data::SchemaVersionId;
use worth_foundational::facade::{AspectKey, FieldKey};
use worth_relational_branch::internal_port::indexes::data::DerivedIndexEntries;

const SCOPED: DerivedIndexId = DerivedIndexId(1);
const GLOBAL: DerivedIndexId = DerivedIndexId(2);

fn state() -> IndexingState {
    let mut state = IndexingState::default();
    for (index_id, branch_scoped) in [(SCOPED, true), (GLOBAL, false)] {
        state.insert_definition(DerivedIndexDefinition {
            index_id,
            name: format!("carriage-{}", index_id.0),
            branch_scoped,
            unique_entity_kind: None,
            kind: DerivedIndexKind::EntityField {
                field_locator:
                    crate::contracts::transactions::data::aspect_field_patch::planned_single_field_locator(
                        AspectKey::new("name").unwrap(),
                        FieldKey::new("name").unwrap(),
                    ),
            },
        });
    }
    state
}

fn generation(index: DerivedIndexId, id: u64, branch: &str) -> Arc<DerivedIndexGeneration> {
    Arc::new(DerivedIndexGeneration {
        index_id: index,
        generation_id: DerivedIndexGenerationId(id),
        source_commit_id: CommitId(id),
        source_branch_id: BranchId(branch.into()),
        applicability: DerivedIndexApplicability {
            branch_id: BranchId(branch.into()),
            version_id: VersionId(id),
            schema_version: SchemaVersionId(1),
        },
        status: DerivedIndexPublicationStatus::Published,
        entries: DerivedIndexEntries::EntityField(Default::default()),
    })
}

fn basis(branch: &str, bindings: &[(DerivedIndexId, u64)]) -> IndexBasisCheckpoint {
    IndexBasisCheckpoint {
        branch: BranchId(branch.into()),
        commit: CommitId(9),
        version: VersionId(9),
        schema: SchemaVersionId(1),
        empty: Vec::new(),
        bindings: bindings
            .iter()
            .map(|(index, id)| (*index, DerivedIndexGenerationId(*id)))
            .collect(),
    }
}

fn issued(branch: &BranchId) -> bool {
    matches!(branch.0.as_str(), "main" | "archived")
}

#[test]
fn deleted_fork_scoped_generation_and_its_selections_are_omitted() {
    let state = state();
    let carriage = state.issued_branch_carriage(&issued);
    // Ascending by (index, generation), as both writers supply it.
    let mut generations = vec![
        generation(SCOPED, 1, "main"),
        generation(SCOPED, 2, "deleted"),
        generation(SCOPED, 3, "archived"),
        generation(GLOBAL, 4, "deleted"),
    ];
    let mut bases = vec![
        basis("archived", &[(SCOPED, 3), (GLOBAL, 4)]),
        basis("deleted", &[(SCOPED, 2)]),
        basis("main", &[(SCOPED, 1), (GLOBAL, 4)]),
        // A live descendant still binds what its deleted fork source authored.
        basis("main", &[(SCOPED, 2)]),
    ];
    carriage.retain(&mut generations, &mut bases);
    let kept: Vec<_> = generations
        .iter()
        .map(|generation| generation.generation_id.0)
        .collect();
    // A global generation names no branch authority, whoever published it.
    assert_eq!(kept, [1, 3, 4]);
    assert_eq!(
        bases,
        [
            basis("archived", &[(SCOPED, 3), (GLOBAL, 4)]),
            basis("main", &[(SCOPED, 1), (GLOBAL, 4)]),
        ]
    );
    // Every kept selection binds only kept generations: nothing dangles.
    for basis in &bases {
        for (index, id) in &basis.bindings {
            assert!(generations
                .iter()
                .any(|row| row.index_id == *index && row.generation_id == *id));
        }
    }
}

#[test]
fn fully_issued_roster_is_carried_unchanged() {
    let state = state();
    let carriage = state.issued_branch_carriage(&issued);
    let mut generations = vec![generation(SCOPED, 1, "main"), generation(GLOBAL, 2, "main")];
    let mut bases = vec![basis("main", &[(SCOPED, 1), (GLOBAL, 2)])];
    let (before_generations, before_bases) = (generations.clone(), bases.clone());
    carriage.retain(&mut generations, &mut bases);
    assert_eq!(generations, before_generations);
    assert_eq!(bases, before_bases);
}

#[test]
fn undefined_generation_is_left_to_reopen_admission() {
    let state = state();
    let carriage = state.issued_branch_carriage(&issued);
    // Admission refuses a generation without a definition; carriage never hides it.
    assert!(carriage.carries_generation(&generation(DerivedIndexId(7), 1, "deleted")));
}
