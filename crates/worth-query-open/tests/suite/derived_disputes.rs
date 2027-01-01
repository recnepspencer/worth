//! Two independently authored rules can merge structurally and still
//! disagree. Only the producer declares which facts settle that disagreement.
use super::fixture::{config, principal, text, TextKey, OWNER};
use std::num::NonZeroU8;
use worth_query_decl::lowering::{
    ApprovalRule, ApprovalTrigger, BranchPolicyDecl, WorthBranchPolicy,
};
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, BranchProtection, EntityRef,
    QuorumExpr, RebacPolicy, WorthBinaryValue, WorthBranch, WorthEntity, WorthProducer,
};
use worth_query_host::{
    BranchId, ConflictReview, DerivedChoice, Home, RefusalKind, Session, Side, SnapshotRead, MAIN,
};
use worth_query_open::{RamDisk, RamMedia};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, WorthBinaryValue)]
#[worth(name = "policy.action")]
#[repr(u8)]
pub enum Action {
    Allow = 1,
    Deny = 2,
    Ambiguous = 3,
}

use Action::{Allow, Ambiguous, Deny};
mod authority;
mod contributions;
mod publication;
mod shared;

#[derive(WorthEntity)]
#[worth(name = "policy.key")]
pub struct Key {
    pub name: BoundedString<32768>,
}

#[derive(WorthEntity)]
#[worth(name = "policy.rule", disclosed_with = Key, keyed = TextKey)]
pub struct Rule {
    pub key: EntityRef<Key>,
    pub position: i64,
    #[worth(sensitive)]
    pub action: Action,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "policy.applies", from = Rule, to = Key)]
pub struct Applies;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "policy.precedes", from = Rule, to = Rule, acyclic)]
pub struct Precedes;

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "policy.op")]
#[repr(u8)]
pub enum PolicyOp {
    InsertKey {
        name: BoundedString<32768>,
    } = 1,
    SetKeyName {
        key: EntityRef<Key>,
        name: BoundedString<32768>,
    } = 2,
    MoveKeyScope {
        key: EntityRef<Key>,
        scope: u64,
    } = 3,
    DeleteKey {
        key: EntityRef<Key>,
    } = 4,
    InsertRule {
        key: EntityRef<Key>,
        id: BoundedString<64>,
        action: Action,
        position: i64,
    } = 5,
    SetRuleAction {
        rule: EntityRef<Rule>,
        action: Action,
    } = 6,
    SetRulePosition {
        rule: EntityRef<Rule>,
        position: i64,
    } = 7,
    RelateApplies {
        rule: EntityRef<Rule>,
        key: EntityRef<Key>,
    } = 8,
    UnrelateApplies {
        rule: EntityRef<Rule>,
        key: EntityRef<Key>,
    } = 9,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.policy_out",version=1,life=owner)]
pub struct PolicyOut {
    pub keys: worth_query_decl::BoundedVec<EntityRef<Key>, 4096>,
    pub rules: worth_query_decl::BoundedVec<EntityRef<Rule>, 4096>,
}

#[worth_query_host::action(name = "policy.edit", writes(Key, Rule, Applies))]
pub fn edit(
    d: &mut worth_query_host::Draft<'_, Policies, Edit>,
    ops: worth_query_decl::BoundedVec<PolicyOp, 4096>,
) -> Result<PolicyOut, worth_query_host::Error> {
    let mut out = PolicyOut::default();
    for op in ops.as_slice().iter().cloned() {
        match op {
            PolicyOp::InsertKey { name } => out.keys.try_push(d.insert(Key { name })?)?,
            PolicyOp::SetKeyName { key, name } => d.set(key, Key::NAME, name)?,
            PolicyOp::MoveKeyScope { key, scope } => {
                d.move_scope(key, worth_query_decl::ScopeKey::__from_raw_storage(scope))?
            }
            PolicyOp::DeleteKey { key } => d.delete(key)?,
            PolicyOp::InsertRule {
                key,
                id,
                action,
                position,
            } => {
                let rule = d.insert_child(
                    key,
                    &TextKey(id),
                    Rule {
                        key,
                        action,
                        position,
                    },
                )?;
                d.relate::<Applies>(rule, key)?;
                out.rules.try_push(rule)?;
            }
            PolicyOp::SetRuleAction { rule, action } => d.set(rule, Rule::ACTION, action)?,
            PolicyOp::SetRulePosition { rule, position } => {
                d.set(rule, Rule::POSITION, position)?
            }
            PolicyOp::RelateApplies { rule, key } => d.relate::<Applies>(rule, key)?,
            PolicyOp::UnrelateApplies { rule, key } => d.unrelate::<Applies>(rule, key)?,
        }
    }
    Ok(out)
}

#[derive(WorthProducer)]
#[worth(name = "policy.effective", subject = Key, output = Action, reads(Key::NAME, Rule::{ACTION, POSITION}), incoming(Applies, Precedes), disputes(Precedes))]
pub struct EffectivePolicy;

pub struct Approval;
impl ::worth_query_decl::__macro::WorthDeclaration for Approval {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
impl WorthBranchPolicy for Approval {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new(
        "policy.review",
        &[],
        &[ApprovalRule::new(
            "policy.vote",
            ApprovalTrigger::Always,
            QuorumExpr::AtLeast {
                count: NonZeroU8::MIN,
                ability: Ability::Approve,
                distinct_from_authors: true,
            },
        )],
    );
}

#[derive(WorthBranch)]
#[worth(name = "main", policy = Approval, forbid_direct_writes)]
pub struct Main;

#[worth_query_host::action(name = "policy.program.act_new", writes(Key, Rule, Applies))]
pub fn act_new(
    d: &mut worth_query_host::Draft<'_, Policies, ActNew>,
) -> Result<
    (
        worth_query_decl::EntityRef<Key>,
        worth_query_decl::EntityRef<Key>,
    ),
    worth_query_host::Error,
> {
    Ok((
        d.insert(Key {
            name: text("reports"),
        })?,
        d.insert(Key {
            name: text("billing"),
        })?,
    ))
}

worth_program! {
    pub struct Policies;
    name: "policy.program",


    declare: [Approval, Main, Key, Rule, EffectivePolicy, Edit, Applies, Precedes, ActNew],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<Policies> {
    worth_query_open::HomeBuilder::<Policies>::new(RamMedia::new(disk), config())
        .bind_producer::<EffectivePolicy>(|reads, key| {
            reads.read_field(key, Key::NAME)?;
            let mut maximal = Vec::new();
            let mut answer = None;
            for rule in reads.incoming::<Applies>(key)? {
                if !reads.incoming::<Precedes>(rule)?.is_empty() {
                    continue;
                }
                let action = reads.read_field(rule, Rule::ACTION)?;
                let position = reads.read_field(rule, Rule::POSITION)?;
                for &(other, previous, at) in &maximal {
                    if action != previous && position.abs_diff(at) <= 1 {
                        reads.dispute_precedence::<Precedes>(rule, other)?;
                        answer = Some(Ambiguous);
                    }
                }
                maximal.push((rule, action, position));
                answer.get_or_insert(action);
            }
            Ok(answer.unwrap_or(Deny))
        })
        .open()
        .unwrap()
        .0
}

type Reviewer = Session<Policies>;
type RuleId = EntityRef<Rule>;

fn insert(
    actor: &Reviewer,
    branch: BranchId,
    key: EntityRef<Key>,
    id: &[u8],
    action: Action,
) -> RuleId {
    insert_at(actor, branch, key, id, action, 0)
}

fn insert_at(
    actor: &Reviewer,
    branch: BranchId,
    key: EntityRef<Key>,
    id: &[u8],
    action: Action,
    position: i64,
) -> RuleId {
    actor.branches().switch(branch).unwrap();
    let rule = actor
        .act(Edit {
            ops: worth_query_decl::BoundedVec::new(vec![PolicyOp::InsertRule {
                key,
                id: text(std::str::from_utf8(id).unwrap()),
                action,
                position,
            }])
            .unwrap(),
        })
        .unwrap()
        .rules[0];
    actor.branches().switch(MAIN).unwrap();
    rule
}

struct World {
    home: Home<Policies>,
    actor: Reviewer,
    other: Reviewer,
    source: BranchId,
    reports: EntityRef<Key>,
    billing: EntityRef<Key>,
    protection: BranchProtection,
}

impl World {
    fn new(disk: &RamDisk, name: &str) -> Self {
        let home = open(disk);
        let actor = home.session(principal(&home, "author", OWNER)).unwrap();
        let other = home
            .session(principal(
                &home,
                "peer",
                &[OWNER, &[Ability::Approve]].concat(),
            ))
            .unwrap();
        let protection = worth_query_ops::OpsHome::new(&home)
            .governance()
            .protection(MAIN)
            .unwrap();
        worth_query_ops::OpsHome::new(&home)
            .governance()
            .protect(MAIN, BranchProtection::open())
            .unwrap();
        let (reports, billing) = actor.act(ActNew {}).unwrap();
        let source = actor.branches().create(name).unwrap();
        Self {
            home,
            actor,
            other,
            source,
            reports,
            billing,
            protection,
        }
    }

    fn disagree(&self, ids: [&[u8]; 2]) -> [RuleId; 2] {
        let [a, b] = ids;
        [
            insert(&self.actor, MAIN, self.reports, a, Allow),
            insert(&self.actor, self.source, self.reports, b, Deny),
        ]
    }

    fn review(&self) -> ConflictReview<Policies> {
        self.actor
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(self.source))
            .unwrap()
    }
}

fn choose(
    review: &ConflictReview<Policies>,
    choice: impl Into<DerivedChoice>,
) -> ConflictReview<Policies> {
    let mut choices = review.clone_merge().unwrap();
    let derived: Vec<_> = review
        .conflicts()
        .iter()
        .filter(|c| {
            matches!(
                c,
                worth_query_host::Conflict::Relation {
                    directions: Some(_),
                    ..
                }
            )
        })
        .collect();
    assert_eq!(derived.len(), 1);
    choices.resolve(derived[0], choice.into()).unwrap();
    choices
}

#[test]
fn unresolved_policy_blocks_landing_but_both_directions_preview_independently() {
    use worth_query_ops::OpsReadExt;
    let w = World::new(&RamDisk::new(), "incoming");
    let [local, remote] = w.disagree([b"local", b"remote"]);
    let branches = w.actor.branches();
    let before_pin = w.actor.pin().unwrap();
    let review = w.review();
    assert!(review
        .conflicts()
        .iter()
        .all(|c| !matches!(c, worth_query_host::Conflict::Field { .. })));
    assert!(review.conflicts().iter().all(|c| !matches!(
        c,
        worth_query_host::Conflict::Relation {
            directions: None,
            ..
        }
    )));
    assert!(review
        .conflicts()
        .iter()
        .all(|c| !matches!(c, worth_query_host::Conflict::Delete { .. })));
    assert_eq!(
        review
            .with_candidate(|p| p.output::<EffectivePolicy>(w.reports))
            .unwrap(),
        Some(Ambiguous)
    );
    assert!(matches!(branches.merge_branch(w.source, None, None),
        Err(ref __e) if __e.code() == "REL_MERGE_CONFLICTS"));
    let preview = |side, winner, loser, action| {
        let choices = choose(&review, side);
        let dispute = review
            .conflicts()
            .iter()
            .find(|c| {
                matches!(
                    c,
                    worth_query_host::Conflict::Relation {
                        directions: Some(_),
                        ..
                    }
                )
            })
            .unwrap();
        assert_eq!(dispute.entity(), w.reports.id());
        let worth_query_host::Conflict::Relation {
            directions: Some(dirs),
            ..
        } = *dispute
        else {
            unreachable!()
        };
        assert_eq!(
            dirs,
            [
                DerivedChoice::TargetBeforeSource,
                DerivedChoice::SourceBeforeTarget
            ]
        );
        assert!(review
            .clone_merge()
            .unwrap()
            .resolve(dispute, DerivedChoice::FirstBeforeSecond)
            .is_err());
        assert_eq!(dispute.alternative::<Precedes>(side), Some((winner, loser)));
        assert_eq!(
            choices
                .with_candidate(|p| p.output::<EffectivePolicy>(w.reports))
                .unwrap(),
            Some(action)
        );
        let chosen = {
            let mut _r = choices.clone_merge().unwrap();
            _r.refresh().unwrap();
            _r
        };
        assert!(chosen.conflicts().iter().all(|c| !matches!(
            c,
            worth_query_host::Conflict::Relation {
                directions: Some(_),
                ..
            }
        )));
        let (out, edges) = chosen
            .with_candidate(|p| {
                Ok((
                    p.output::<EffectivePolicy>(w.reports)?,
                    p.edge_diff_from(&before_pin)?,
                ))
            })
            .unwrap();
        assert_eq!(out, Some(action));
        assert!(edges
            .iter()
            .any(|e| e.kind == worth_query_host::EdgeChangeKind::Added
                && e.from == winner.id()
                && e.to == loser.id()
                && e.relation == "policy.precedes"));
        chosen.digest().unwrap()
    };
    let ours = preview(Side::Target, local, remote, Allow);
    let theirs = preview(Side::Source, remote, local, Deny);
    assert_ne!(ours, theirs);
    assert_ne!(ours, review.digest().unwrap());
    assert_eq!(
        w.actor
            .pin()
            .unwrap()
            .output::<EffectivePolicy>(w.reports)
            .unwrap(),
        Some(Allow)
    );
    assert_eq!(
        w.actor
            .pin_at(worth_query_host::PinTarget::Branch(w.source))
            .unwrap()
            .output::<EffectivePolicy>(w.reports)
            .unwrap(),
        Some(Deny)
    );
}

#[test]
fn agreeing_or_disjoint_rules_land_without_any_decision() {
    for disjoint in [false, true] {
        let w = World::new(&RamDisk::new(), "team");
        insert(&w.actor, MAIN, w.reports, b"a", Allow);
        let (key, action) = if disjoint {
            (w.billing, Deny)
        } else {
            (w.reports, Allow)
        };
        insert(&w.actor, w.source, key, b"b", action);
        let review = w.review();
        assert!(review.conflicts().iter().all(|c| !matches!(
            c,
            worth_query_host::Conflict::Relation {
                directions: Some(_),
                ..
            }
        )));
        w.actor
            .branches()
            .merge_branch(w.source, Some(review.digest().unwrap()), None)
            .unwrap();
        let pin = w.actor.pin().unwrap();
        assert_eq!(
            pin.output::<EffectivePolicy>(w.reports).unwrap(),
            Some(Allow)
        );
        assert_eq!(pin.output::<EffectivePolicy>(key).unwrap(), Some(action));
    }
}

#[test]
fn two_derived_disputes_on_one_subject_resolve_independently_in_opposite_directions() {
    use worth_query_host::{Conflict, LandingOutcome, Resolution};
    use worth_query_ops::OpsReadExt;

    let w = World::new(&RamDisk::new(), "opposite-derived");
    let first_target = insert_at(&w.actor, MAIN, w.reports, b"a-target", Allow, 10);
    let first_source = insert_at(&w.actor, w.source, w.reports, b"a-source", Deny, 10);
    let second_target = insert_at(&w.actor, MAIN, w.reports, b"b-target", Allow, 20);
    let second_source = insert_at(&w.actor, w.source, w.reports, b"b-source", Deny, 20);

    let mut review = w.review();
    let derived: Vec<Conflict> = review
        .conflicts()
        .iter()
        .filter(|c| {
            matches!(
                c,
                Conflict::Relation {
                    directions: Some(_),
                    ..
                }
            )
        })
        .cloned()
        .collect();
    assert_eq!(derived.len(), 2, "two distinct disputes on one subject");
    assert_eq!(derived[0].entity(), w.reports.id());
    assert_eq!(derived[1].entity(), w.reports.id());
    assert_ne!(
        derived[0], derived[1],
        "distinct derived disputes on one subject must not compare equal"
    );

    let first_edge = derived[0]
        .alternative::<Precedes>(DerivedChoice::TargetBeforeSource)
        .unwrap();
    let second_edge = derived[1]
        .alternative::<Precedes>(DerivedChoice::SourceBeforeTarget)
        .unwrap();
    assert_ne!(first_edge, second_edge);

    review
        .resolve(&derived[0], DerivedChoice::TargetBeforeSource)
        .unwrap();
    review
        .resolve(&derived[1], DerivedChoice::SourceBeforeTarget)
        .unwrap();

    assert_eq!(
        review.chosen(&derived[0]).unwrap(),
        Some(Resolution::Derived(DerivedChoice::TargetBeforeSource))
    );
    assert_eq!(
        review.chosen(&derived[1]).unwrap(),
        Some(Resolution::Derived(DerivedChoice::SourceBeforeTarget))
    );

    let outcome = review.commit(None, None).unwrap();
    assert!(matches!(outcome, LandingOutcome::Landed { .. }));

    let pin = w.actor.pin().unwrap();
    assert!(pin.edge::<Precedes>(first_edge.0, first_edge.1).unwrap());
    assert!(pin.edge::<Precedes>(second_edge.0, second_edge.1).unwrap());
    // Verify opposite branch directions actually landed: one Target->Source, one Source->Target.
    let expected_first = (first_target, first_source);
    let expected_second = (second_source, second_target);
    assert!(
        (first_edge == expected_first && second_edge == expected_second)
            || (first_edge == (second_target, second_source)
                && second_edge == (first_source, first_target))
    );
}
