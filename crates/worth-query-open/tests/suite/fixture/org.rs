//! An org chart whose employees are the home's principals, placed on
//! branches as rows: a path rule lets whoever manages an expense's
//! submitter read, approve and protect it, so an edge between two placed
//! principals decides authority on its own branch alone.

use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityId, EntityRef, Hop, PathRule,
    RebacPolicy, Rights, ScopeKey, WorthAbilities, WorthAction, WorthEntity, WorthQuery,
    WorthRelation,
};
use worth_query_host::{Acted, BranchId, Error, Grant, GrantTarget, Home, Run, Session, MAIN};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};
use worth_query_ops::OpsDraftAdvancedExt;

use super::{clock, rights_on, text, HOME};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(name = "org.abilities")]
pub enum OrgAbility {
    Approve,
}

pub const APPROVE: Ability = OrgAbility::Approve.ability();

/// The program's principals, placed on a branch as rows.
#[derive(WorthEntity)]
#[worth(name = "org.employee", principal)]
pub struct Employee {
    pub name: BoundedString<16>,
}

/// A team: a group its members' grants reach through.
#[derive(WorthEntity)]
#[worth(name = "org.team")]
pub struct Team {
    pub name: BoundedString<16>,
}

#[derive(WorthEntity)]
#[worth(name = "org.expense")]
pub struct Expense {
    pub amount: i64,
    pub approved: bool,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "org.manages", from = Employee, to = Employee, no_self_edge)]
pub struct Manages;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "org.submitted_by", from = Expense, to = Employee)]
pub struct SubmittedBy;

#[derive(WorthAction)]
#[worth(
    name = "org.organize",
    writes(Employee, Team, Expense, Manages, SubmittedBy)
)]
pub struct Organize {}

#[derive(WorthAction)]
#[worth(name = "org.approve", writes(Expense), requires = OrgAbility::Approve)]
pub struct ApproveExpense {}

#[derive(WorthQuery)]
#[worth(name = "org.expenses", from = Expense, ability = Read, order_by(amount))]
pub struct Expenses;

/// Whoever manages an expense's submitter reads, writes, approves and
/// protects it.
pub fn managers_approve() -> BranchAuthorization {
    let rights = Rights::of(&[Ability::Read, Ability::Write, APPROVE, Ability::Protect]);
    let rule = PathRule::allow(rights)
        .hop(Hop::out(SubmittedBy::RELATION.kind()))
        .hop(Hop::back(Manages::RELATION.kind()));
    BranchAuthorization::all_from(RebacPolicy::new().path(rule))
}

worth_program! {
    pub struct Org;
    name: "org.chart",
    entities: [Employee, Team, Expense],
    relations: [Manages, SubmittedBy],
    queries: [Expenses],
    actions: [Organize, ApproveExpense],
    abilities: [OrgAbility],
    authorization: managers_approve(),
}

/// The partition every org row is written in.
pub const STAFF: ScopeKey = ScopeKey::DEFAULT;
/// Two teams' partitions, for grants delegated from one to the other.
pub const TEAM_A: ScopeKey = ScopeKey::__from_raw_storage(1);
pub const TEAM_B: ScopeKey = ScopeKey::__from_raw_storage(2);

pub fn org_home() -> Home<Org> {
    let config = HomeConfig::new(HOME, clock(), CursorKey::new([3; 32]));
    worth_query_open::HomeBuilder::<Org>::new(RamMedia::new(&RamDisk::new()), config)
        .open()
        .expect("the org home opens")
        .0
}

/// Registers `name`, able to enter, read, commit and fork on `MAIN` (and
/// on every fork of it made since; a branch right reaches no row) and
/// holding `rows` on `STAFF`.
pub fn staff(home: &Home<Org>, name: &str, rows: &[Ability]) -> EntityId {
    let who = home
        .govern(|tx| tx.set_principal(name.as_bytes(), true))
        .unwrap()
        .0;
    let on_main = &[
        Ability::Read,
        Ability::Enter,
        Ability::Commit,
        Ability::Fork,
    ];
    owner_grant(
        home,
        &format!("{name}@main"),
        who,
        on_main,
        GrantTarget::Branch(MAIN),
    );
    if !rows.is_empty() {
        let label = format!("{name}@staff");
        owner_grant(home, &label, who, rows, GrantTarget::Scope(STAFF));
    }
    who
}

/// The home owner's grant `label` of `abilities` on `target` to `who`.
pub fn owner_grant(
    home: &Home<Org>,
    label: &str,
    who: EntityId,
    abilities: &[Ability],
    target: GrantTarget,
) -> Grant {
    let id = worth_query_host::grant_named(label.as_bytes());
    let grant = Grant::allow(id, who, rights_on(target, abilities), target);
    home.govern(|tx| tx.grant(&grant)).unwrap();
    grant
}

/// Runs `Organize` as `session`, on its branch.
pub fn organize<R>(
    session: &Session<Org>,
    mut write: impl FnMut(&mut worth_query_host::Draft<'_, Org, Organize>) -> Result<R, Error>,
) -> Result<R, Error> {
    session
        .act(Run::fresh(session.principal(), Organize {}), |draft, _| {
            write(draft)
        })
        .and_then(Acted::executed)
        .map(|(value, _)| value)
}

/// An HR session writing `STAFF`, with Ada and Bob registered and placed
/// on `MAIN`, and one expense Bob submitted there.
pub struct Chart {
    pub home: Home<Org>,
    pub hr: Session<Org>,
    pub ada: EntityRef<Employee>,
    pub bob: EntityRef<Employee>,
    pub expense: EntityRef<Expense>,
}

pub fn chart() -> Chart {
    let home = org_home();
    let hr = home
        .session(staff(&home, "hr", &[Ability::Read, Ability::Write]))
        .unwrap();
    let (ada, bob) = (staff(&home, "ada", &[]), staff(&home, "bob", &[]));
    let (ada, bob, expense) = organize(&hr, |w| {
        let ada = w.place_principal(ada, Employee { name: text("ada") })?;
        let bob = w.place_principal(bob, Employee { name: text("bob") })?;
        let expense = w.insert(Expense {
            amount: 40,
            approved: false,
        })?;
        w.relate::<SubmittedBy>(expense, bob)?;
        Ok((ada, bob, expense))
    })
    .unwrap();
    Chart {
        home,
        hr,
        ada,
        bob,
        expense,
    }
}

impl Chart {
    /// HR's fork of `MAIN` called `name`, every branch grant inherited.
    pub fn fork(&self, name: &str) -> BranchId {
        self.hr.branches().create(name).unwrap()
    }

    /// Whether Ada manages Bob on `branch`, changed there by HR.
    pub fn manages(&self, branch: BranchId, managing: bool) {
        self.hr.branches().switch(branch).unwrap();
        organize(&self.hr, |w| match managing {
            true => w.relate::<Manages>(self.ada, self.bob),
            false => w.unrelate::<Manages>(self.ada, self.bob),
        })
        .unwrap();
        self.hr.branches().switch(MAIN).unwrap();
    }

    /// A session of `who` standing on `branch`.
    pub fn on(&self, who: EntityId, branch: BranchId) -> Session<Org> {
        let session = self.home.session(who).unwrap();
        session.branches().switch(branch).unwrap();
        session
    }

    /// Approves the expense as `session`, on its branch.
    pub fn approve(&self, session: &Session<Org>) -> Result<(), Error> {
        session
            .act(Run::fresh(self.expense, ApproveExpense {}), |w, _| {
                w.set(self.expense, Expense::APPROVED, true)
            })
            .and_then(Acted::executed)
            .map(drop)
    }
}
