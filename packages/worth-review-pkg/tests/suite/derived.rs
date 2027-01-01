use super::cad_review::{grant, Part, DESIGNING};
use std::sync::Arc;
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, ScopeKey,
    Timestamp, WorthEntity, WorthKey,
};
use worth_query_host::{Acted, Draft, GrantTarget, HomeId, Resolution, Run, Side, MAIN};
use worth_query_open::{CursorKey, HomeBuilder, HomeConfig, ManualClock, RamDisk, RamMedia};
use worth_review_pkg::ReviewCandidate;

worth_program! {
    pub struct Rules;
    name: "cad.rules",
    declare: [Part, Rule, CreatePart, AddRule, Applies, Precedes, Priority],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(name = "cad.rule_key", version = 1, life = owner)]
pub struct RuleKey(pub i64);
#[derive(WorthEntity)]
#[worth(name="cad.rule", disclosed_with=Part, keyed=RuleKey)]
pub struct Rule {
    pub subject: EntityRef<Part>,
    pub value: i64,
}

#[worth_query_host::action(name = "cad.create", writes(Part))]
pub fn create_part(
    d: &mut Draft<'_, Rules, CreatePart>,
) -> Result<EntityRef<Part>, worth_query_host::Error> {
    d.insert(Part {
        name: BoundedString::new("assembly")?,
        x: 0,
        y: 0,
    })
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="cad.applies", from=Rule, to=Part)]
pub struct Applies;
#[derive(worth_query_decl::WorthRelation)]
#[worth(name="cad.precedes", from=Rule, to=Rule, acyclic)]
pub struct Precedes;
#[derive(worth_query_decl::WorthProducer)]
#[worth(name="cad.priority", subject=Part, output=i64, reads(Part::X, Rule::VALUE), incoming(Applies, Precedes), disputes(Precedes))]
pub struct Priority;

#[worth_query_host::action(name = "cad.add_rule", writes(Rule, Applies))]
pub fn add_rule(
    d: &mut Draft<'_, Rules, AddRule>,
    subject: EntityRef<Part>,
    x: i64,
) -> Result<(), worth_query_host::Error> {
    let rule = d.insert_child(subject, &RuleKey(x), Rule { subject, value: x })?;
    d.relate::<Applies>(rule, subject)
}

#[test]
fn entity_resolution_displays_the_selected_precedence_direction() {
    let (home, _) = HomeBuilder::<Rules>::new(
        RamMedia::new(&RamDisk::new()),
        HomeConfig::new(
            HomeId::from_bytes([4; 16]),
            Arc::new(ManualClock::new(Timestamp::from_unix_micros(1))),
            CursorKey::new([3; 32]),
        ),
    )
    .bind_producer::<Priority>(|reads, subject| {
        reads.read_field(subject, Part::X)?;
        let mut first = None;
        for rule in reads.incoming::<Applies>(subject)? {
            if reads.incoming::<Precedes>(rule)?.is_empty() {
                reads.read_field(rule, Rule::VALUE)?;
                if let Some(other) = first {
                    reads.dispute_precedence::<Precedes>(rule, other)?;
                }
                first = Some(rule);
            }
        }
        Ok(0)
    })
    .open()
    .unwrap();
    let designer = grant(
        &home,
        "creator",
        &[Ability::Read, Ability::Write, Ability::Merge],
        GrantTarget::Scope(ScopeKey::DEFAULT),
    );
    grant(&home, "creator", DESIGNING, GrantTarget::Branch(MAIN));
    let main = home.session(designer).unwrap();
    let author = home.session(designer).unwrap();
    let subject = main
        .act(Run::fresh(CreatePart {}))
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let branch = main.branches().create("rules").unwrap();
    author.branches().switch(branch).unwrap();
    for (session, x) in [(&main, 1), (&author, 2)] {
        session
            .act(Run::fresh(AddRule { subject, x }))
            .and_then(Acted::executed)
            .unwrap();
    }
    let mut candidate = ReviewCandidate::open(&main, &author).unwrap();
    assert_eq!(
        candidate.conflicts().len(),
        1,
        "{:?}",
        candidate.conflicts()
    );
    candidate.resolve(subject.id(), Side::Source).unwrap();
    let conflicts = candidate.conflicts();
    assert_eq!(conflicts.len(), 1);
    assert_eq!(
        conflicts.first().unwrap().resolution,
        Some(Resolution::Derived(
            worth_query_host::DerivedChoice::SourceBeforeTarget
        ))
    );
}
