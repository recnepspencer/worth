//! Two independently authored rules can merge structurally and still
//! disagree. Only the producer declares which facts settle that disagreement.
use super::fixture::{config, principal, text, OWNER};
use std::num::NonZeroU8;
use worth_query_decl::{
    worth_program, ApprovalRule, ApprovalTrigger, BoundedString, BranchAuthorization,
    BranchPolicyDecl, EntityRef, QuorumExpr, RebacPolicy, WorthAction, WorthBinaryValue,
    WorthBranch, WorthBranchPolicy, WorthProducer, WorthSchema,
};
use worth_query_host::{
    Ability, Acted, BranchId, BranchProtection, DerivedChoice, Error, Home, MergeResolutions,
    MergeReview, RamDisk, RamMedia, RefusalKind, Run, Session, Side, SnapshotRead, MAIN,
};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, WorthBinaryValue)]
#[worth(namespace = "policy.action")]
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

#[derive(WorthSchema)]
#[worth(entity = "policy.key")]
pub struct Key {
    pub name: BoundedString<32768>,
}

#[derive(WorthSchema)]
#[worth(entity = "policy.rule", disclosed_with = Key)]
pub struct Rule {
    pub key: EntityRef<Key>,
    pub position: i64,
    #[worth(sensitive)]
    pub action: Action,
}

#[derive(WorthSchema)]
#[worth(relation = "policy.applies", from = Rule, to = Key)]
pub struct Applies;

#[derive(WorthSchema)]
#[worth(relation = "policy.precedes", from = Rule, to = Rule, acyclic)]
pub struct Precedes;

#[derive(WorthAction)]
#[worth(action = "policy.edit", writes(Key, Rule, Applies))]
pub struct Edit {}

#[derive(WorthProducer)]
#[worth(producer = "policy.effective", evaluation = fresh, output = Action, reads(Key, Rule), required)]
pub struct EffectivePolicy;

pub struct Approval;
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
#[worth(branch = "main", policy = Approval, forbid_direct_writes)]
pub struct Main;

worth_program! {
    pub struct Policies;
    name: "policy.program", entities: [Key, Rule], relations: [Applies, Precedes],
    actions: [Edit], producers: [EffectivePolicy], branches: [Main], policies: [Approval],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<Policies> {
    Home::<Policies>::builder(RamMedia::new(disk), config())
        .produce::<EffectivePolicy, Key>(|reads, key| {
            reads.field(key, Key::NAME)?;
            let mut maximal = Vec::new();
            let mut answer = None;
            for rule in reads.neighbors_in::<Applies>(key)? {
                if !reads.neighbors_in::<Precedes>(rule)?.is_empty() {
                    continue;
                }
                let action = reads.field(rule, Rule::ACTION)?;
                let position = reads.field(rule, Rule::POSITION)?;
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
        .act::<Edit, _>(Run::Fresh, key.id(), None, |d| {
            let rule = d.insert_class_child_keyed(
                key,
                id,
                Rule {
                    key,
                    action,
                    position,
                },
            )?;
            d.relate::<Applies>(rule, key)?;
            Ok(rule)
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;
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
        let protection = home.governance().protection(MAIN).unwrap();
        home.governance()
            .protect(MAIN, BranchProtection::open())
            .unwrap();
        let ((reports, billing), _) = actor
            .act::<Edit, _>(Run::Fresh, actor.principal(), None, |d| {
                Ok((
                    d.insert(Key {
                        name: text("reports"),
                    })?,
                    d.insert(Key {
                        name: text("billing"),
                    })?,
                ))
            })
            .and_then(Acted::executed)
            .unwrap();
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

    fn review(&self) -> MergeReview<Policies> {
        self.actor
            .branches()
            .preview_merge(self.source, None)
            .unwrap()
    }
}

fn choose(
    review: &MergeReview<Policies>,
    choice: impl Into<DerivedChoice>,
) -> MergeResolutions<Policies> {
    let mut choices = review.resolutions();
    assert_eq!(review.derived_conflicts().len(), 1);
    review
        .choose_derived(&mut choices, &review.derived_conflicts()[0], choice)
        .unwrap();
    choices
}

#[test]
fn unresolved_policy_blocks_landing_but_both_directions_preview_independently() {
    let w = World::new(&RamDisk::new(), "incoming");
    let [local, remote] = w.disagree([b"local", b"remote"]);
    let branches = w.actor.branches();
    let review = w.review();
    assert!(review.field_conflicts().is_empty());
    assert!(review.edge_conflicts().next().is_none());
    assert!(review.lifecycle_conflicts().is_empty());
    assert_eq!(
        review
            .with_candidate(&review.resolutions(), |p| p
                .produced::<EffectivePolicy, _>(w.reports))
            .unwrap(),
        Some(Ambiguous)
    );
    assert!(matches!(branches.merge_branch(w.source, None, None, None),
        Err(Error::Relational(e)) if matches!(*e, worth_relational::Error::MergeConflicts { conflicts: 1 })));
    let preview = |side, winner, loser, action| {
        let choices = choose(&review, side);
        let dispute = &review.derived_conflicts()[0];
        assert_eq!(dispute.subject(), w.reports.id());
        assert_eq!(
            dispute.directions(),
            [
                DerivedChoice::TargetBeforeSource,
                DerivedChoice::SourceBeforeTarget
            ]
        );
        assert!(review
            .choose_derived(
                &mut review.resolutions(),
                dispute,
                DerivedChoice::FirstBeforeSecond
            )
            .is_err());
        assert_eq!(dispute.alternative::<Precedes>(side), Some((winner, loser)));
        assert_eq!(
            review
                .with_candidate(&choices, |p| p.produced::<EffectivePolicy, _>(w.reports))
                .unwrap(),
            Some(action)
        );
        let chosen = branches.preview_merge(w.source, Some(&choices)).unwrap();
        assert!(chosen.derived_conflicts().is_empty());
        assert_eq!(
            chosen
                .with_candidate(&chosen.resolutions(), |p| p
                    .produced::<EffectivePolicy, _>(w.reports))
                .unwrap(),
            Some(action)
        );
        assert!(chosen.landed_edges().unwrap().iter().any(|e| e.added
            && e.from == winner.id()
            && e.to == loser.id()
            && e.relation == "policy.precedes"));
        chosen.digest()
    };
    let ours = preview(Side::Target, local, remote, Allow);
    let theirs = preview(Side::Source, remote, local, Deny);
    assert_ne!(ours, theirs);
    assert_ne!(ours, review.digest());
    assert_eq!(
        w.actor
            .pin()
            .unwrap()
            .produced::<EffectivePolicy, _>(w.reports)
            .unwrap(),
        Some(Allow)
    );
    assert_eq!(
        w.actor
            .pin_branch(w.source)
            .unwrap()
            .produced::<EffectivePolicy, _>(w.reports)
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
        assert!(review.derived_conflicts().is_empty());
        w.actor
            .branches()
            .merge_branch(w.source, None, Some(review.digest()), None)
            .unwrap();
        let pin = w.actor.pin().unwrap();
        assert_eq!(
            pin.produced::<EffectivePolicy, _>(w.reports).unwrap(),
            Some(Allow)
        );
        assert_eq!(
            pin.produced::<EffectivePolicy, _>(key).unwrap(),
            Some(action)
        );
    }
}
