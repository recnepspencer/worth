//! A real home, its archive and the last child restored from it, with one
//! person's rights observed after every step.

use worth_authz::{
    Ability, Error as AuthzError, FreshAuthRefusal, Grant, GrantTarget, Hop, IntentDigest,
    PathRule, RebacPolicy, RelationKind, Rights,
};
use worth_home::{ForkNote, ForkPlan, Home, LaterAuthority, PrefixReport, Restored};
use worth_id::{BranchId, EntityId};
use worth_relational::{DurabilityPolicy, Error, ForkGrantCeiling, MAIN};
use worth_store::{RamDisk, VerifiedChain};

use super::super::{change, grant_id, Archived};
use crate::suite::disclosed_reads::secrets::{proven, ONCE};
use crate::suite::fixture::{self, labelled, LINK, SCOPE};
use crate::suite::quint_traces::{int, string};

pub(super) type Observation = Vec<(&'static str, String)>;

/// Added to the rights a grant row gives: it denies them, it names the
/// group instead of the person, it is written under emergency access.
pub(super) const DENY: u8 = 4;
pub(super) const GROUP: u8 = 8;
pub(super) const GLASS: u8 = 16;
const STEP_UP: u64 = 6;

/// What a commit leaves in force: two rows each on the scope, `MAIN` and
/// the fork, coded as above.
#[derive(Clone, Copy, Default)]
pub(super) struct Authority {
    pub(super) active: bool,
    pub(super) member: bool,
    pub(super) rows: [u8; 6],
}

/// A home with one row, linked to the group, and the archive that began
/// when it opened.
pub(super) struct Bench {
    home: Home,
    person: EntityId,
    group: EntityId,
    row: EntityId,
    archived: Archived,
    held: Authority,
    fork: Option<BranchId>,
    point: u64,
    read: Option<PrefixReport>,
    child: Option<Home>,
    rule: &'static str,
    pub(super) seen: Vec<Observation>,
}

/// The parameters of one step.
#[derive(Clone, Copy, Default)]
struct Step {
    spend: bool,
    most: u8,
    found: Option<PrefixReport>,
}

fn rights(code: u8, [one, two]: [Ability; 2]) -> Rights {
    let held = [(1, one), (2, two)].map(|(bit, ability)| (code & bit != 0).then_some(ability));
    Rights::of(&held.into_iter().flatten().collect::<Vec<_>>())
}

impl Bench {
    pub(super) fn new(rule: &'static str) -> Self {
        let reads = Rights::of(&[Ability::Read]);
        let hop = Hop::out(RelationKind::new(LINK));
        let by_link = |path: PathRule| RebacPolicy::new().path(path.hop(hop));
        let policy = match rule {
            "allows" => by_link(PathRule::allow(reads)),
            "withholds" => by_link(PathRule::deny(reads)),
            _ => RebacPolicy::new(),
        };
        let schema = fixture::schema_under(policy.clone());
        let home = fixture::open(&RamDisk::new(), schema, &fixture::clock());
        let [row, person, group] = ["row", "person", "group"].map(|name| labelled(&home, name, 1));
        // The person may always enter MAIN, which is no right recorded here.
        change(&home, |tx| {
            let (id, enter) = (grant_id(900), Rights::of(&[Ability::Enter]));
            tx.grant(&Grant::allow(id, person, enter, GrantTarget::Branch(MAIN)))?;
            tx.relate(LINK, row, group)
        });
        let archived = Archived::under(&home, policy);
        let mut bench = Self {
            home,
            person,
            group,
            row,
            point: archived.base.cut.through,
            archived,
            held: Authority::default(),
            fork: None,
            read: None,
            child: None,
            rule,
            seen: Vec::new(),
        };
        bench.observe("open", Step::default());
        bench
    }

    fn grant(&self, slot: usize, code: u8) -> (GrantTarget, EntityId, Option<Grant>) {
        let branch = match slot {
            0 | 1 => None,
            2 | 3 => Some(MAIN),
            _ => self.fork,
        };
        let target = branch.map_or(GrantTarget::Scope(SCOPE), GrantTarget::Branch);
        // A fork's row shares its id with the MAIN row it was made from.
        let id = grant_id(1 + slot as u64 % 2);
        let abilities = match branch {
            None => [Ability::Read, Ability::ReadSensitive],
            Some(_) => [Ability::Fork, Ability::Merge],
        };
        let who = [self.person, self.group][usize::from(code & GROUP != 0)];
        let grant = match code & DENY {
            0 => Grant::allow(id, who, rights(code, abilities), target),
            _ => Grant::deny(id, who, rights(code, abilities), target),
        };
        let grant = match branch {
            Some(branch) if code & GLASS != 0 => grant.emergency(branch),
            _ => grant,
        };
        (target, id, (code != 0).then_some(grant))
    }

    /// What the person may do on the scope, `MAIN` and the fork of `home`.
    fn access(&self, home: &Home) -> [i64; 3] {
        let view = home.view(MAIN, self.person, None).unwrap();
        let scope = [
            view.permits(Ability::Read, GrantTarget::Entity(self.row)),
            view.permits(Ability::ReadSensitive, GrantTarget::Scope(SCOPE)),
        ];
        let on = |branch| {
            let view = home.view(branch, self.person, None).unwrap();
            [Ability::Fork, Ability::Merge].map(|ability| view.allows_on_branch(ability))
        };
        let fork = self.fork.filter(|fork| home.branch(*fork).is_ok());
        let fork = fork.map_or([Ok(false), Ok(false)], on);
        [scope, on(MAIN), fork]
            .map(|[one, two]| i64::from(one.unwrap()) + 2 * i64::from(two.unwrap()))
    }

    fn observe(&mut self, op: &str, step: Step) {
        let found = step.found.map(|report| report.later_revocations);
        let count = |count: Option<u64>| int(count.unwrap_or(0) as i64);
        let base = self.archived.base.cut.through;
        let mut fields = vec![
            ("op", string(op)),
            ("rule", string(self.rule)),
            ("active", self.held.active.to_string()),
            ("member", self.held.member.to_string()),
            ("spend", step.spend.to_string()),
        ];
        let names = ["g1", "g2", "g3", "g4", "g5", "g6"];
        let rows = self.held.rows.map(|code| int(i64::from(code)));
        fields.extend(names.into_iter().zip(rows));
        fields.extend([
            ("most", int(i64::from(step.most))),
            ("through", count(found.map(|found| found.through - base))),
            ("principals", count(found.map(|found| found.principals))),
            ("memberships", count(found.map(|found| found.memberships))),
            ("grants", count(found.map(|found| found.grants))),
            ("nonces", count(found.map(|found| found.spent_nonces))),
            ("inapplicable", count(found.map(|found| found.inapplicable))),
        ]);
        let home = self.access(&self.home).map(int);
        fields.extend(["home0", "home1", "home2"].into_iter().zip(home));
        fields.push(("born", self.child.is_some().to_string()));
        let child = self
            .child
            .as_ref()
            .map_or([0; 3], |child| self.access(child));
        let names = ["child0", "child1", "child2"];
        fields.extend(names.into_iter().zip(child.map(int)));
        fields.push(("accepts", self.accepts().to_string()));
        self.seen.push(fields);
    }

    /// One commit that leaves `held` in force and may spend the step-up.
    pub(super) fn commit(&mut self, held: Authority, spends: bool) {
        self.child = None;
        let (person, group, was) = (self.person, self.group, self.held);
        let by = (person, IntentDigest::new([1; 32]));
        change(&self.home, |tx| {
            if held.active != was.active {
                tx.set_principal(person, held.active)?;
            }
            match (was.member, held.member) {
                (false, true) => tx.add_member(person, group)?,
                (true, false) => tx.remove_member(person, group)?,
                _ => {}
            }
            for slot in (0..6).filter(|slot| held.rows[*slot] != was.rows[*slot]) {
                match self.grant(slot, held.rows[slot]) {
                    (_, _, Some(grant)) => tx.grant(&grant)?,
                    (target, id, None) => tx.revoke(target, id)?,
                }
            }
            if spends {
                tx.spend_fresh_auth(by.0, by.1, proven(&self.home, by, (STEP_UP, ONCE)))?;
            }
            Ok(())
        });
        self.held = held;
        let step = Step {
            spend: spends,
            ..Step::default()
        };
        self.observe("commit", step);
    }

    /// Forks `MAIN`, its allows clamped to the rights in `most`.
    pub(super) fn fork(&mut self, most: u8) {
        self.child = None;
        let ceiling = rights(most, [Ability::Fork, Ability::Merge]);
        let plan = ForkPlan {
            ceiling: ForkGrantCeiling::at_most(ceiling),
            ..ForkPlan::from(DurabilityPolicy::PowerLossDurable)
        };
        self.fork = Some(self.home.fork(MAIN, plan, ForkNote::None).unwrap());
        for slot in [4, 5] {
            let code = self.held.rows[slot - 2];
            let left = if code & DENY == 0 {
                code & !3 | code & most
            } else {
                code
            };
            let copied = code & GLASS == 0 && left & 3 != 0;
            self.held.rows[slot] = if copied { left } else { 0 };
        }
        let step = Step {
            most,
            ..Step::default()
        };
        self.observe("fork", step);
    }

    pub(super) fn cut(&mut self) {
        self.child = None;
        let chain = self.archived.through_now(&self.home);
        self.point = end(&chain).unwrap_or(self.point);
        self.observe("cut", Step::default());
    }

    pub(super) fn inspect(&mut self) {
        self.child = None;
        let chain = self.archived.through_now(&self.home);
        let found = self.archived.inspect(&chain, self.point);
        self.read = Some(found);
        let step = Step {
            found: Some(found),
            ..Step::default()
        };
        self.observe("inspect", step);
    }

    /// Whether a child was published under the decision `op` names.
    pub(super) fn restore(&mut self, op: &str) -> bool {
        let later = match op {
            "refuse" => LaterAuthority::Refuse,
            "apply" => LaterAuthority::Apply,
            _ => LaterAuthority::Acknowledge(Box::new(self.read.unwrap())),
        };
        let chain = self.archived.through_now(&self.home);
        let (disk, clock) = (RamDisk::new(), fixture::clock());
        let cut = (&chain, self.point);
        let found = match self.archived.restore_at(cut, &disk, &clock, later) {
            Restored::Child(child, found) => {
                self.child = Some(*child);
                found
            }
            Restored::RevokedLater(found) => {
                self.child = None;
                *found
            }
        };
        let step = Step {
            found: Some(found),
            ..Step::default()
        };
        self.observe(op, step);
        self.child.is_some()
    }

    /// Whether the last child's ledger takes the step-up.
    fn accepts(&self) -> bool {
        let Some(child) = &self.child else {
            return false;
        };
        let by = (self.person, IntentDigest::new([1; 32]));
        let mut tx = child.begin(MAIN, None).unwrap();
        match tx.spend_fresh_auth(by.0, by.1, proven(child, by, (STEP_UP, ONCE))) {
            Ok(_) => true,
            Err(Error::Authz(AuthzError::FreshAuthRefused {
                refusal: FreshAuthRefusal::AlreadySpent,
            })) => false,
            Err(other) => panic!("the step-up failed: {other}"),
        }
    }
}

fn end(chain: &VerifiedChain) -> Option<u64> {
    chain.records().last().map(|last| last.lsn().get())
}
