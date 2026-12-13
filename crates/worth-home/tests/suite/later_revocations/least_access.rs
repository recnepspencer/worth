//! Over many worlds, a child restored with the later withdrawals applied
//! opens nothing that the point or the archive's end withholds, and one
//! restored undecided is published only where nothing was lost.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use worth_authz::{
    Ability, Grant, GrantTarget, Hop, PathRule, PurposeId, RebacPolicy, RelationKind, Rights,
};
use worth_home::{Home, LaterAuthority, Restored};
use worth_id::EntityId;
use worth_relational::{Reader, Tx, MAIN};
use worth_store::{RamDisk, VerifiedChain};
use worth_value::Timestamp;

use super::{change, grant_id, Archived};
use crate::suite::fixture::{self, labelled, LINK, SCOPE};

const PEOPLE: usize = 2;
/// The people, then three groups.
const SUBJECTS: usize = PEOPLE + 3;
const PURPOSE: PurposeId = PurposeId::new(7);
const ABILITIES: [Ability; 3] = [Ability::Read, Ability::Write, Ability::Merge];

/// The authority one moment holds.
#[derive(Clone, Debug, Default, PartialEq)]
struct Authority {
    suspended: BTreeSet<usize>,
    /// `(member, group)` by subject index.
    members: BTreeSet<(usize, usize)>,
    grants: BTreeMap<u64, Grant>,
}

/// A deterministic stream of choices.
struct Choices(u64);

impl Choices {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) % bound as u64) as usize
    }
}

/// A home with one row, linked to one of the subjects.
struct World {
    home: Home,
    policy: RebacPolicy,
    row: EntityId,
    subjects: [EntityId; SUBJECTS],
}

/// Everything anyone may do, at two instants and for two purposes.
type Access = BTreeSet<(usize, usize, bool, Ability, GrantTarget)>;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_unix_micros(seconds * 1_000_000)
}

impl World {
    fn new(policy: RebacPolicy, linked: usize) -> Self {
        let schema = fixture::schema_under(policy.clone());
        let home = fixture::open(&RamDisk::new(), schema, &fixture::clock());
        let row = labelled(&home, "row", 1);
        let subjects = std::array::from_fn(|i| labelled(&home, &format!("subject {i}"), 1));
        change(&home, |tx| {
            for (slot, who) in (900..).zip(&subjects[..PEOPLE]) {
                tx.set_principal(*who, true)?;
                let enter = Rights::of(&[Ability::Enter]);
                let main = GrantTarget::Branch(MAIN);
                tx.grant(&Grant::allow(grant_id(slot), *who, enter, main))?;
            }
            tx.relate(LINK, row, subjects[linked])
        });
        Self {
            home,
            policy,
            row,
            subjects,
        }
    }

    /// Moves the home from `from` to `to` in one commit.
    fn turn(&self, from: &Authority, to: &Authority) {
        change(&self.home, |tx: &mut Tx| {
            for who in from.suspended.symmetric_difference(&to.suspended) {
                tx.set_principal(self.subjects[*who], !to.suspended.contains(who))?;
            }
            for &(member, group) in from.members.difference(&to.members) {
                tx.remove_member(self.subjects[member], self.subjects[group])?;
            }
            for &(member, group) in to.members.difference(&from.members) {
                tx.add_member(self.subjects[member], self.subjects[group])?;
            }
            for (id, old) in &from.grants {
                if to
                    .grants
                    .get(id)
                    .is_none_or(|new| new.target() != old.target())
                {
                    tx.revoke(old.target(), old.id())?;
                }
            }
            for (id, new) in &to.grants {
                if from.grants.get(id) != Some(new) {
                    tx.grant(new)?;
                }
            }
            Ok(())
        });
    }

    /// Restores `lsn` and answers all the access its child gives.
    fn access(
        &self,
        archived: &Archived,
        cut: (&VerifiedChain, u64),
        later: LaterAuthority,
    ) -> Option<Access> {
        let clock = fixture::clock();
        let Restored::Child(child, _) = archived.restore_at(cut, &RamDisk::new(), &clock, later)
        else {
            return None;
        };
        let mut access = Access::new();
        let targets = [GrantTarget::Scope(SCOPE), GrantTarget::Entity(self.row)];
        for instant in 0..2 {
            for (who, subject) in self.subjects[..PEOPLE].iter().enumerate() {
                for purpose in [None, Some(PURPOSE)] {
                    let reader = Reader::new(*subject).for_purpose(purpose);
                    let view = child.view(MAIN, reader, None).unwrap();
                    for ability in ABILITIES {
                        for target in targets {
                            if view.permits(ability, target).unwrap() {
                                access.insert((instant, who, purpose.is_some(), ability, target));
                            }
                        }
                    }
                }
            }
            clock.advance(Duration::from_secs(10)).unwrap();
        }
        Some(access)
    }

    /// Judges every way to restore `point` once `end` has followed it:
    /// whether access was lost, and whether the losses could be applied.
    fn judge(&self, point: &Authority, end: &Authority) -> (bool, bool) {
        self.turn(&Authority::default(), point);
        let mut archived = Archived::under(&self.home, self.policy.clone());
        self.turn(point, end);
        let chain = archived.through_now(&self.home);
        let lsn = archived.base.cut.through;
        let through = chain.records().last().map_or(lsn, |last| last.lsn().get());
        let found = archived.inspect(&chain, lsn);
        let read = LaterAuthority::Acknowledge(Box::new(found));
        let then = self.access(&archived, (&chain, lsn), read).unwrap();
        let now = self.access(&archived, (&chain, through), LaterAuthority::Refuse);
        let now = now.expect("nothing follows the archive's end");
        let lost = !then.is_subset(&now);
        let told = || format!("{point:?}\nthen {end:?}\nunder {:?}", self.policy);
        match self.access(&archived, (&chain, lsn), LaterAuthority::Refuse) {
            Some(child) => assert!(!lost && child == then, "lost access returned\n{}", told()),
            None => assert!(!found.later_revocations.is_empty()),
        }
        let applied = self.access(&archived, (&chain, lsn), LaterAuthority::Apply);
        assert_eq!(applied.is_none(), found.later_revocations.inapplicable > 0);
        if let Some(child) = &applied {
            let least = &then & &now;
            let beyond: Vec<_> = child.difference(&least).collect();
            assert!(beyond.is_empty(), "opened {beyond:?}\n{}", told());
        }
        (lost, applied.is_some())
    }
}

/// Every form one grant row takes in the matrix: the person's, then two
/// given to somebody else.
fn forms(id: EntityId, [who, other]: [EntityId; PEOPLE]) -> [Option<Grant>; 12] {
    let row = GrantTarget::Scope(SCOPE);
    let allow = |who, abilities| Grant::allow(id, who, Rights::of(abilities), row);
    let deny = |who, abilities| Grant::deny(id, who, Rights::of(abilities), row);
    let both = allow(who, &[Ability::Read, Ability::Write]);
    [
        None,
        Some(allow(who, &[Ability::Read])),
        Some(both),
        Some(both.expiring_at(at(5))),
        Some(both.starting_at(at(5))),
        Some(both.for_purpose(PURPOSE)),
        Some(allow(who, &[Ability::Read, Ability::Merge]).with_ceiling(3)),
        Some(deny(who, &[Ability::Write])),
        Some(deny(who, &[Ability::Write, Ability::Merge]).expiring_at(at(5))),
        Some(deny(who, &[Ability::Read]).starting_at(at(5))),
        Some(allow(other, &[Ability::Read, Ability::Write])),
        Some(deny(other, &[Ability::Read, Ability::Write])),
    ]
}

#[test]
fn no_rewrite_of_one_grant_opens_more_than_either_version() {
    let (mut lost, mut applied) = (0, 0);
    // Beside the row, the person holds everything or nothing, so that a
    // rewritten denial has something to withhold.
    for standing in [false, true] {
        for (was, is) in (0..12).flat_map(|was| (0..12).map(move |is| (was, is))) {
            let world = World::new(RebacPolicy::new(), 4);
            let forms = forms(grant_id(1), [world.subjects[0], world.subjects[1]]);
            let holding = |form: Option<Grant>| {
                let mut grants: BTreeMap<_, _> = form.map(|grant| (1, grant)).into_iter().collect();
                if standing {
                    let (who, scope) = (world.subjects[0], GrantTarget::Scope(SCOPE));
                    let all = Grant::allow(grant_id(2), who, Rights::of(&ABILITIES), scope);
                    grants.insert(2, all);
                }
                Authority {
                    grants,
                    ..Authority::default()
                }
            };
            let outcome = world.judge(&holding(forms[was]), &holding(forms[is]));
            lost += usize::from(outcome.0);
            applied += usize::from(outcome.0 && outcome.1);
        }
    }
    assert!(lost > 60 && applied > 60, "{lost} lost, {applied} applied");
}

fn some_grant(choices: &mut Choices, world: &World, slot: u64) -> Grant {
    let who = world.subjects[choices.below(SUBJECTS)];
    let target = match choices.below(3) {
        0 => GrantTarget::Entity(world.row),
        _ => GrantTarget::Scope(SCOPE),
    };
    let mut abilities: Vec<_> = (ABILITIES.into_iter())
        .filter(|_| choices.below(2) == 0)
        .collect();
    abilities.push(ABILITIES[choices.below(ABILITIES.len())]);
    let rights = Rights::of(&abilities);
    let id = grant_id(slot);
    if choices.below(3) == 0 {
        return Grant::deny(id, who, rights, target);
    }
    let mut grant = Grant::allow(id, who, rights, target);
    match choices.below(6) {
        0 => grant = grant.expiring_at(at(5)),
        1 => grant = grant.for_purpose(PURPOSE),
        2 | 3 => grant = grant.delegable(),
        _ => {}
    }
    if slot > 1 && choices.below(4) == 0 {
        grant = grant.delegated_from(grant_id(slot - 1));
    }
    grant
}

/// Changes `authority` in `steps` places.
fn moved(
    choices: &mut Choices,
    world: &World,
    mut authority: Authority,
    steps: usize,
) -> Authority {
    // Groups only ever join later groups, so the hierarchy has no cycle.
    for _ in 0..steps {
        match choices.below(8) {
            0 => {
                let who = choices.below(PEOPLE);
                if !authority.suspended.remove(&who) {
                    authority.suspended.insert(who);
                }
            }
            1..4 => {
                let group = PEOPLE + choices.below(SUBJECTS - PEOPLE);
                let edge = (choices.below(group), group);
                if !authority.members.remove(&edge) {
                    authority.members.insert(edge);
                }
            }
            step => {
                let slot = 1 + choices.below(4) as u64;
                if step == 4 {
                    authority.grants.remove(&slot);
                } else {
                    let grant = some_grant(choices, world, slot);
                    authority.grants.insert(slot, grant);
                }
            }
        }
    }
    authority
}

#[test]
fn no_later_history_opens_more_than_the_point_or_the_archives_end() {
    let link = RelationKind::new(LINK);
    let rights = Rights::of(&[Ability::Read, Ability::Write]);
    let policies = [
        RebacPolicy::new(),
        RebacPolicy::new().deny_on_relation(link, rights),
        RebacPolicy::new().path(PathRule::deny(rights).hop(Hop::out(link))),
        RebacPolicy::new().path(PathRule::allow(rights).hop(Hop::out(link))),
    ];
    for (seed, policy) in (1..).zip(policies) {
        let mut choices = Choices(seed);
        let (mut lost, mut applied, mut kept) = (0, 0, 0);
        for _ in 0..60 {
            let world = World::new(policy.clone(), choices.below(SUBJECTS));
            let point = moved(&mut choices, &world, Authority::default(), 8);
            let steps = 2 + choices.below(5);
            let end = moved(&mut choices, &world, point.clone(), steps);
            let outcome = world.judge(&point, &end);
            lost += usize::from(outcome.0);
            applied += usize::from(outcome.0 && outcome.1);
            kept += usize::from(!outcome.0);
        }
        assert!(
            lost >= 10 && applied >= 5 && kept >= 10,
            "{lost} lost, {applied} applied, {kept} kept under {policy:?}"
        );
    }
}
