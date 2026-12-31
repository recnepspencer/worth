//! Two independently authored rules can merge structurally and still
//! disagree. Only the producer declares which facts settle that disagreement.
use super::fixture::{config, principal, text, OWNER};
use std::num::NonZeroU8;
use worth_query_decl::{
    worth_program, Ability, ApprovalRule, ApprovalTrigger, BoundedString, BranchAuthorization,
    BranchPolicyDecl, BranchProtection, EntityRef, QuorumExpr, RebacPolicy, WorthAction,
    WorthBinaryValue, WorthBranch, WorthBranchPolicy, WorthEntity, WorthProducer,
};
use worth_query_host::{
    Acted, BranchId, ConflictReview, DerivedChoice, Home, RefusalKind, Run, Session, Side,
    SnapshotRead, MAIN,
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
#[worth(name = "policy.rule", disclosed_with = Key)]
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

#[derive(WorthAction)]
#[worth(name = "policy.edit", writes(Key, Rule, Applies))]
pub struct Edit {}

#[derive(WorthProducer)]
#[worth(name = "policy.effective", subject = Key, output = Action, reads(Key::NAME, Rule::{ACTION, POSITION}), incoming(Applies, Precedes), disputes(Precedes))]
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
#[worth(name = "main", policy = Approval, forbid_direct_writes)]
pub struct Main;

worth_program! {
    pub struct Policies;
    name: "policy.program", entities: [Key, Rule], relations: [Applies, Precedes],
    actions: [Edit], producers: [EffectivePolicy], branches: [Main], policies: [Approval],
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
        .act(Run::fresh(key, Edit {}), |d, _| {
            let rule = d.insert_child(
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
        let protection = worth_query_ops::OpsHome::new(&home)
            .governance()
            .protection(MAIN)
            .unwrap();
        worth_query_ops::OpsHome::new(&home)
            .governance()
            .protect(MAIN, BranchProtection::open())
            .unwrap();
        let ((reports, billing), _) = actor
            .act(Run::fresh(actor.principal(), Edit {}), |d, _| {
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
