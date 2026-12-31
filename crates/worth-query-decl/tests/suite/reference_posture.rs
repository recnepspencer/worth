//! Admission sees through wrappers and checks relation declarations, not just names.
use super::relation_rules::{BlockedBy, Milestone, PartOf, Task};
use std::collections::{BTreeMap, BTreeSet};
use worth_query_decl::{
    lowering::FieldDecl, lowering::ProgramParts, lowering::References, Direction, EntityId,
    EntityRef, NameStanding, NamedRef, PersistentNameId, ProgramDecl, Watch, WorthBinaryValue,
    WorthBranchPolicy, WorthEntity, WorthNamingScheme, WorthRelation,
};

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "plan.part_of", from = Task, to = Milestone, max_out = 1)]
pub struct OtherDeclaration;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "plan.retired", from = Task, to = Milestone)]
pub struct Retired;

#[derive(WorthEntity)]
#[worth(name = "plan.task")]
pub struct OtherTask {
    pub revision: u64,
}

#[test]
fn coverage_counts_a_self_relation_in_each_direction_and_requires_exact_watches() {
    let parts = ProgramParts {
        entities: &[Task::ENTITY, Milestone::ENTITY],
        relations: &[PartOf::RELATION, BlockedBy::RELATION],
        ..ProgramParts::EMPTY
    };
    let program = ProgramDecl::assemble("plan", 1, &parts).unwrap();
    let parent = Watch::links::<PartOf>();
    let blocked = Watch::links::<BlockedBy>();
    let outgoing =
        |entries: &[Watch]| program.require_relation_coverage::<Task>(Direction::Outgoing, entries);
    outgoing(&[parent, blocked]).unwrap();
    for invalid in [
        &[parent][..],
        &[blocked],
        &[parent, parent, blocked],
        &[blocked, Watch::links::<OtherDeclaration>()],
        &[blocked, Watch::links::<Retired>()],
        &[Watch::rows::<Task>(), parent, blocked],
    ] {
        assert!(outgoing(invalid).is_err());
    }
    program
        .require_relation_coverage::<Task>(Direction::Incoming, [blocked])
        .unwrap();
    assert!(program
        .require_relation_coverage::<Task>(Direction::Incoming, [])
        .is_err());
    assert!(program
        .require_relation_coverage::<Task>(Direction::Incoming, [blocked, parent])
        .is_err());
    assert!(program
        .require_relation_coverage::<OtherTask>(Direction::Incoming, [blocked])
        .is_err());
    program
        .require_relation_coverage::<Milestone>(Direction::Incoming, [parent])
        .unwrap();
    program
        .require_relation_coverage::<Milestone>(Direction::Outgoing, [])
        .unwrap();
}

#[derive(WorthBinaryValue)]
#[worth(name = "plan.selection")]
#[repr(u8)]
pub enum Selection {
    Empty = 1,
    Many(Vec<BTreeMap<u64, BTreeSet<EntityRef<Task>>>>) = 2,
}

#[derive(WorthBinaryValue)]
#[worth(name = "plan.archive")]
pub struct Archive {
    pub raw: Option<EntityId>,
}

#[derive(WorthBinaryValue)]
#[worth(name = "plan.snapshot")]
pub struct Snapshot {
    pub selected: Option<[Selection; 2]>,
}

#[derive(WorthBinaryValue)]
#[worth(name = "plan.import", opaque(layout = 1, max_bytes = 16))]
pub struct Import(pub Vec<u8>);

#[derive(WorthEntity)]
#[worth(name = "plan.note", disclosed_with = Task)]
pub struct Note {
    pub task: EntityRef<Task>,
    pub secondary: Option<EntityRef<Milestone>>,
}

#[test]
fn unclassified_references_survive_nested_codecs_and_an_unrelated_class_owner() {
    assert_eq!(
        FieldDecl::of::<Snapshot>("selected").references(),
        References::Entities
    );
    assert_eq!(
        FieldDecl::of::<Import>("import").references(),
        References::Unknown
    );
    assert_eq!(
        FieldDecl::of::<BTreeMap<EntityRef<Task>, u64>>("map").references(),
        References::Entities
    );
    #[derive(WorthBinaryValue)]
    #[worth(name = "plan.tuples")]
    struct Tuples(Vec<Option<(bool, u64)>>);
    assert_eq!(
        FieldDecl::of::<Tuples>("tuples").references(),
        References::None
    );
    let parts = ProgramParts {
        entities: &[Task::ENTITY, Milestone::ENTITY, Note::ENTITY],
        ..ProgramParts::EMPTY
    };
    let err = ProgramDecl::assemble("plan", 1, &parts).unwrap_err();
    assert!(err.to_string().contains("secondary"));
    const NESTED: FieldDecl = FieldDecl::of::<Option<Snapshot>>("history");
    const ARCHIVE: FieldDecl = FieldDecl::of::<Archive>("archive");
    const RAW: FieldDecl = FieldDecl::of::<Import>("original");
    const BLANK: FieldDecl = NESTED.weak_ref("  ");
    const HISTORY: FieldDecl = NESTED.weak_ref("archived selection");
    const BYTES: FieldDecl = RAW.weak_ref("external archive, no live targets");
    let admit = |fields| {
        ProgramDecl::assemble(
            "plan",
            1,
            &ProgramParts {
                entities: fields,
                ..ProgramParts::EMPTY
            },
        )
    };
    assert!(admit(const { &[Task::ENTITY.fields(&[NESTED])] }).is_err());
    assert!(admit(const { &[Task::ENTITY.fields(&[BLANK])] }).is_err());
    assert_eq!(ARCHIVE.references(), References::Entities);
    assert!(admit(const { &[Task::ENTITY.fields(&[ARCHIVE])] }).is_err());
    assert!(admit(const { &[Task::ENTITY.fields(&[RAW])] }).is_err());
    admit(const { &[Task::ENTITY.fields(&[HISTORY, BYTES])] }).unwrap();
}

#[derive(WorthEntity)]
#[worth(name = "plan.card")]
pub struct Card {
    #[worth(link = Current)]
    pub current: EntityRef<Task>,
    #[worth(link = Previous)]
    pub previous: Option<EntityRef<Task>>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "plan.current", from = Card, to = Task, max_out = 1)]
pub struct Current;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "plan.previous", from = Card, to = Task, max_out = 1, on_delete = cascade)]
pub struct Previous;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "plan.current", from = Card, to = Task, max_out = 1)]
pub struct Twin;

#[test]
fn parallel_links_require_both_registered_relations_and_the_exact_endpoints() {
    let parts = ProgramParts {
        entities: &[Card::ENTITY, Task::ENTITY],
        ..ProgramParts::EMPTY
    };
    let admit = |relations| ProgramDecl::assemble("plan", 1, &ProgramParts { relations, ..parts });
    admit(const { &[Current::RELATION, Previous::RELATION] }).unwrap();
    assert!(admit(const { &[Current::RELATION] }).is_err());
    assert!(admit(const { &[Previous::RELATION, Twin::RELATION] }).is_err());
    assert!(admit(const { &[Previous::RELATION, Current::RELATION.laws(&[])] }).is_err());
    assert!(admit(const { &[Previous::RELATION, Current::RELATION.identifiable()] }).is_err());
    let wrong = ProgramParts {
        entities: &[Card::ENTITY, OtherTask::ENTITY],
        relations: &[Current::RELATION, Previous::RELATION],
        ..parts
    };
    assert!(ProgramDecl::assemble("plan", 1, &wrong).is_err());
}

#[derive(WorthEntity)]
#[worth(name = "plan.queue")]
pub struct Queue {
    #[worth(link = Many)]
    pub item: EntityRef<Task>,
}
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "plan.many", from = Queue, to = Task)]
pub struct Many;

#[derive(WorthEntity)]
#[worth(name = "plan.review")]
pub struct Review {
    #[worth(link = Detached)]
    pub item: Option<EntityRef<Task>>,
}
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "plan.detached", from = Review, to = Task, max_out = 1, on_delete = detach)]
pub struct Detached;

#[derive(WorthEntity)]
#[worth(name = "plan.assignment")]
pub struct Assignment {
    #[worth(link = Reversed)]
    pub item: EntityRef<Task>,
}
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "plan.reversed", from = Task, to = Assignment, max_out = 1)]
pub struct Reversed;

#[test]
fn a_scalar_link_requires_the_forward_single_target_and_a_compatible_delete_rule() {
    let rows = ProgramParts::EMPTY;
    for parts in [
        ProgramParts {
            entities: &[Queue::ENTITY, Task::ENTITY],
            relations: &[Many::RELATION],
            ..rows
        },
        ProgramParts {
            entities: &[Review::ENTITY, Task::ENTITY],
            relations: &[Detached::RELATION],
            ..rows
        },
        ProgramParts {
            entities: &[Assignment::ENTITY, Task::ENTITY],
            relations: &[Reversed::RELATION],
            ..rows
        },
    ] {
        let error = ProgramDecl::assemble("plan", 1, &parts).unwrap_err();
        assert!(error.to_string().contains("item"), "{error}");
    }
}

#[derive(Clone, Copy, Eq, PartialEq, worth_query_decl::WorthNameRole)]
#[worth(name = "plan.roles")]
pub enum Role {
    Main = 1,
}
#[derive(worth_query_decl::WorthNamingScheme)]
#[worth(name = "plan.names", entity = Drawing, role = Role)]
pub struct Names;
#[derive(worth_query_decl::WorthReferenceGate)]
#[worth(name = "plan.references")]
pub struct ReferencesGate;
pub struct Release;
impl worth_query_decl::WorthBranchPolicy for Release {
    const POLICY: worth_query_decl::BranchPolicyDecl = worth_query_decl::BranchPolicyDecl::new(
        "plan.release",
        &[worth_query_decl::BranchGateDecl::reference::<ReferencesGate>()],
        &[],
    );
}
#[derive(WorthEntity)]
#[worth(name = "plan.drawing")]
pub struct Drawing {
    #[worth(on_broken = ask, standing = state)]
    pub pick: NamedRef<Names>,
    pub state: NameStanding,
}

#[derive(WorthEntity)]
#[worth(name = "plan.datum", disclosed_with = Drawing)]
pub struct Datum {
    pub drawing: EntityRef<Drawing>,
    #[worth(on_broken = ask, standing = state)]
    pub target: NamedRef<Names>,
    pub state: NameStanding,
}

#[test]
fn a_classless_named_reference_is_refused_at_assembly() {
    let parts = ProgramParts {
        entities: &[Drawing::ENTITY],
        ..ProgramParts::EMPTY
    };
    let error = ProgramDecl::assemble("plan", 1, &parts).unwrap_err();
    let message = error.to_string();
    assert!(message.contains("pick"), "{message}");
    assert!(
        message.contains("named reference requires a disclosure class"),
        "{message}"
    );
}

#[test]
fn a_disclosure_class_owner_and_member_can_both_store_checked_names() {
    let parts = ProgramParts {
        entities: &[Drawing::ENTITY, Datum::ENTITY],
        ..ProgramParts::EMPTY
    };
    let parts = ProgramParts {
        naming: &[Names::SCHEME],
        ..parts
    };
    assert!(ProgramDecl::assemble("plan", 1, &parts)
        .unwrap_err()
        .to_string()
        .contains("reference gate"));
    ProgramDecl::assemble(
        "plan",
        1,
        &ProgramParts {
            policies: &[Release::POLICY],
            ..parts
        },
    )
    .unwrap();
}

#[test]
fn a_name_needs_a_disclosure_safe_standing_even_with_a_historical_reason() {
    const NAME: FieldDecl = FieldDecl::of::<NamedRef<Names>>("pick");
    const CHECKED: FieldDecl = NAME.named::<NamedRef<Names>, NameStanding>(
        1,
        worth_query_decl::lowering::OnBroken::Ask,
        None,
    );
    const ORPHAN: FieldDecl = FieldDecl::of::<NameStanding>("state");
    const STATE: FieldDecl = ORPHAN.standing_for(0);
    const PRIVATE: FieldDecl = CHECKED.sensitive();
    const HIDDEN: FieldDecl = STATE.sensitive();
    const HISTORICAL: FieldDecl = NAME.weak_ref("archived pick");
    let admit = |fields| {
        ProgramDecl::assemble(
            "plan",
            1,
            &ProgramParts {
                entities: fields,
                naming: &[Names::SCHEME],
                policies: &[Release::POLICY],
                ..ProgramParts::EMPTY
            },
        )
    };

    assert_eq!(
        FieldDecl::of::<Option<PersistentNameId>>("name").references(),
        References::Names
    );
    assert!(admit(const { &[Task::ENTITY.fields(&[NAME])] }).is_err());
    assert!(admit(const { &[Task::ENTITY.fields(&[ORPHAN])] }).is_err());
    assert!(admit(const { &[Drawing::ENTITY.fields(&[CHECKED]), Datum::ENTITY] }).is_err());
    assert!(admit(const { &[Drawing::ENTITY.fields(&[PRIVATE, STATE]), Datum::ENTITY] }).is_err());
    admit(const { &[Drawing::ENTITY.fields(&[PRIVATE, HIDDEN]), Datum::ENTITY] }).unwrap();
    assert!(admit(const { &[Task::ENTITY.fields(&[HISTORICAL])] }).is_err());
}

#[test]
fn a_manual_codec_borrowing_a_scalar_fingerprint_is_still_unknown() {
    use worth_query_decl::{
        lowering::ColumnReader, lowering::ColumnWriter, lowering::TypeFingerprint, ValueError,
    };

    struct Manual(u32);
    impl WorthBinaryValue for Manual {
        const FINGERPRINT: TypeFingerprint = u32::FINGERPRINT;
        const MIN_WIRE_BYTES: usize = 4;
        fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
            out.write(&self.0)
        }
        fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
            input.read().map(Self)
        }
    }

    #[derive(WorthBinaryValue)]
    #[worth(name = "plan.known")]
    struct Known(EntityId, Option<PersistentNameId>);

    #[derive(WorthBinaryValue)]
    #[worth(name = "plan.untrusted")]
    struct Untrusted(Known, Option<Manual>);

    const MIXED: FieldDecl = FieldDecl::of::<Known>("mixed").weak_ref("archived");
    const UNKNOWN: FieldDecl = FieldDecl::of::<Untrusted>("unknown").weak_ref("archived");
    assert_eq!(MIXED.references(), References::Both);
    assert_eq!(UNKNOWN.references(), References::Unknown);
    for rows in [
        const { &[Task::ENTITY.fields(&[MIXED])] },
        const { &[Task::ENTITY.fields(&[UNKNOWN])] },
    ] {
        let error = ProgramDecl::assemble(
            "plan",
            1,
            &ProgramParts {
                entities: rows,
                ..ProgramParts::EMPTY
            },
        )
        .unwrap_err();
        assert!(error.to_string().contains("weak_ref"), "{error}");
    }
}
