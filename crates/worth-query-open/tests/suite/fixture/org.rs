//! An org chart whose employees are the home's principals, placed on
//! branches as rows: a path rule lets whoever manages an expense's
//! submitter read, approve and protect it, so an edge between two placed
//! principals decides authority on its own branch alone.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityId, EntityRef, Hop, PathRule,
    RebacPolicy, Rights, ScopeKey, Timestamp, WorthAbilities, WorthBinaryValue, WorthEntity,
    WorthQuery,
};
use worth_query_host::{
    BranchId, Draft, Error, Grant, GrantTarget, Home, LeaseGrant, Session, MAIN,
};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};
use worth_query_ops::OpsDraftAdvancedExt;

use super::{clock, rights_on, text, Interlude, HOME};

#[derive(Clone)]
pub struct OrgHooks {
    pub pause: Interlude,
    pub clock_advance: Arc<Mutex<Option<(Arc<ManualClock>, Duration)>>>,
    pub race_hook: Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>,
}

impl Default for OrgHooks {
    fn default() -> Self {
        Self {
            pause: Interlude::blocking(),
            clock_advance: Arc::default(),
            race_hook: Arc::default(),
        }
    }
}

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

fn org_scope(raw: Option<u64>) -> ScopeKey {
    match raw {
        None => STAFF,
        Some(0) => ScopeKey::DEFAULT,
        Some(n) => ScopeKey::__from_raw_storage(n),
    }
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "org.op")]
#[repr(u8)]
pub enum OrgOp {
    PlaceEmployee {
        scope: Option<u64>,
        who_bytes: [u8; 16],
        name: BoundedString<16>,
    } = 1,
    SetEmployeeName {
        employee: EntityRef<Employee>,
        name: BoundedString<16>,
    } = 2,
    DeleteEmployee {
        employee: EntityRef<Employee>,
    } = 3,
    InsertTeam {
        scope: Option<u64>,
        name: BoundedString<16>,
    } = 4,
    InsertExpense {
        scope: Option<u64>,
        amount: i64,
        approved: bool,
    } = 5,
    SetExpenseAmount {
        expense: EntityRef<Expense>,
        amount: i64,
    } = 6,
    SetExpenseApproved {
        expense: EntityRef<Expense>,
        approved: bool,
    } = 7,
    DeleteExpense {
        expense: EntityRef<Expense>,
    } = 8,
    RelateManages {
        manager: EntityRef<Employee>,
        report: EntityRef<Employee>,
    } = 9,
    UnrelateManages {
        manager: EntityRef<Employee>,
        report: EntityRef<Employee>,
    } = 10,
    RelateSubmittedBy {
        expense: EntityRef<Expense>,
        employee: EntityRef<Employee>,
    } = 11,
    UnrelateSubmittedBy {
        expense: EntityRef<Expense>,
        employee: EntityRef<Employee>,
    } = 12,
    SubmitLastExpenseByLastEmployee = 13,
    AcquireLease {
        subject_bytes: [u8; 16],
        holder_bytes: [u8; 16],
        prior: Option<u64>,
        ttl_secs: u64,
        ttl_nanos: u32,
    } = 14,
    RenewLease {
        subject_bytes: [u8; 16],
        generation: u64,
        ttl_secs: u64,
        ttl_nanos: u32,
    } = 15,
    ReleaseLease {
        subject_bytes: [u8; 16],
        generation: u64,
    } = 16,
    InsertEmployeeRaw {
        scope: Option<u64>,
        name: BoundedString<16>,
    } = 17,
    RequireBeforeWithin {
        within_micros: Vec<u64>,
    } = 18,
    CheckPastDeadlines {
        now_micros: i64,
    } = 19,
    AdvanceHookClock = 20,
    Pause = 21,
    RunRaceHook = 22,
}

#[derive(Clone, Debug, Default, WorthBinaryValue)]
#[worth(name = "org.ops")]
pub struct OrgOps {
    pub ops: Vec<OrgOp>,
}

#[derive(Clone, Debug, Default)]
pub struct OrgResult {
    pub employees: Vec<EntityRef<Employee>>,
    pub teams: Vec<EntityRef<Team>>,
    pub expenses: Vec<EntityRef<Expense>>,
    pub leases: Vec<LeaseGrant>,
}

#[worth_query_host::action(name="org.place_before",writes(Employee),with=OrgHooks)]
pub fn place_before(
    d: &mut Draft<'_, Org, PlaceBefore>,
    hooks: &OrgHooks,
    who_bytes: [u8; 16],
    within_micros: u64,
) -> Result<EntityRef<Employee>, Error> {
    let now = d.now()?;
    d.require(worth_query_host::Precondition::Before(
        now.checked_add_elapsed(Duration::from_micros(within_micros))?,
    ))?;
    if let Some((clock, stall)) = hooks.clock_advance.lock().unwrap().clone() {
        clock.advance(stall)?;
    }
    d.in_scope(org_scope(None)).place_principal(
        EntityId::from_le_bytes(who_bytes),
        Employee { name: text("w") },
    )
}

pub type Organize = OrganizeAct;
#[worth_query_host::action(ephemeral,
    name = "org.organize",
    writes(Employee, Team, Expense, Manages, SubmittedBy),
    with = OrgHooks
)]
pub fn organize_act(
    d: &mut Draft<'_, Org, Organize>,
    hooks: &OrgHooks,
    batch: OrgOps,
) -> Result<OrgResult, Error> {
    let mut out = OrgResult::default();
    for op in batch.ops {
        match op {
            OrgOp::PlaceEmployee {
                scope,
                who_bytes,
                name,
            } => {
                let who = EntityId::from_le_bytes(who_bytes);
                out.employees.push(
                    d.in_scope(org_scope(scope))
                        .place_principal(who, Employee { name })?,
                );
            }
            OrgOp::SetEmployeeName { employee, name } => d.set(employee, Employee::NAME, name)?,
            OrgOp::DeleteEmployee { employee } => d.delete(employee)?,
            OrgOp::InsertTeam { scope, name } => {
                out.teams
                    .push(d.in_scope(org_scope(scope)).insert(Team { name })?);
            }
            OrgOp::InsertExpense {
                scope,
                amount,
                approved,
            } => {
                out.expenses.push(
                    d.in_scope(org_scope(scope))
                        .insert(Expense { amount, approved })?,
                );
            }
            OrgOp::SetExpenseAmount { expense, amount } => {
                d.set(expense, Expense::AMOUNT, amount)?;
            }
            OrgOp::SetExpenseApproved { expense, approved } => {
                d.set(expense, Expense::APPROVED, approved)?;
            }
            OrgOp::DeleteExpense { expense } => d.delete(expense)?,
            OrgOp::RelateManages { manager, report } => d.relate::<Manages>(manager, report)?,
            OrgOp::UnrelateManages { manager, report } => d.unrelate::<Manages>(manager, report)?,
            OrgOp::RelateSubmittedBy { expense, employee } => {
                d.relate::<SubmittedBy>(expense, employee)?;
            }
            OrgOp::UnrelateSubmittedBy { expense, employee } => {
                d.unrelate::<SubmittedBy>(expense, employee)?;
            }
            OrgOp::SubmitLastExpenseByLastEmployee => {
                let e = *out.expenses.last().expect("expense");
                let emp = *out.employees.last().expect("employee");
                d.relate::<SubmittedBy>(e, emp)?;
            }
            OrgOp::AcquireLease {
                subject_bytes,
                holder_bytes,
                prior,
                ttl_secs,
                ttl_nanos,
            } => {
                let lease = d.acquire_lease(
                    EntityId::from_le_bytes(subject_bytes),
                    EntityId::from_le_bytes(holder_bytes),
                    prior,
                    Duration::new(ttl_secs, ttl_nanos),
                )?;
                out.leases.push(lease);
            }
            OrgOp::RenewLease {
                subject_bytes,
                generation,
                ttl_secs,
                ttl_nanos,
            } => {
                let lease = d.renew_lease(
                    EntityId::from_le_bytes(subject_bytes),
                    generation,
                    Duration::new(ttl_secs, ttl_nanos),
                )?;
                out.leases.push(lease);
            }
            OrgOp::ReleaseLease {
                subject_bytes,
                generation,
            } => {
                d.release_lease(EntityId::from_le_bytes(subject_bytes), generation)?;
            }
            OrgOp::InsertEmployeeRaw { scope, name } => {
                out.employees
                    .push(d.in_scope(org_scope(scope)).insert(Employee { name })?);
            }
            OrgOp::RequireBeforeWithin { within_micros } => {
                let now = d.now()?;
                for micros in within_micros {
                    d.require(worth_query_host::Precondition::Before(
                        now.checked_add_elapsed(Duration::from_micros(micros))?,
                    ))?;
                }
            }
            OrgOp::CheckPastDeadlines { now_micros } => {
                let now = Timestamp::from_unix_micros(now_micros);
                for past in [now, Timestamp::from_unix_micros(0)] {
                    let refused = d.require(worth_query_host::Precondition::Before(past));
                    assert!(
                        matches!(refused, Err(ref e) if e.code() == "REL_LEASE_CHANGED"),
                        "refused within the attempt, not at the seal: {}",
                        refused.as_ref().err().unwrap()
                    );
                }
                d.require(worth_query_host::Precondition::Before(now))?;
            }
            OrgOp::AdvanceHookClock => {
                if let Some((clock, stall)) = hooks.clock_advance.lock().unwrap().clone() {
                    clock.advance(stall)?;
                }
            }
            OrgOp::Pause => {
                hooks.pause.pause();
            }
            OrgOp::RunRaceHook => {
                if let Some(f) = hooks.race_hook.lock().unwrap().take() {
                    f();
                }
            }
        }
    }
    Ok(out)
}

impl Organize {
    pub fn one(op: OrgOp) -> Self {
        Self {
            batch: OrgOps { ops: vec![op] },
        }
    }
    pub fn ops(ops: Vec<OrgOp>) -> Self {
        Self {
            batch: OrgOps { ops },
        }
    }
}

#[worth_query_host::action(
    name = "org.approve",
    subject = expense,
    writes(Expense),
    requires = OrgAbility::Approve
)]
pub fn approve_expense(
    d: &mut Draft<'_, Org, ApproveExpense>,
    expense: EntityRef<Expense>,
) -> Result<(), Error> {
    d.set(expense, Expense::APPROVED, true)
}

#[derive(WorthQuery)]
#[worth(name = "org.expenses", from = Expense, ability = Read, order_by(amount))]
pub struct Expenses;

/// Whoever manages an expense's submitter reads, writes, approves and
/// protects it.
pub fn managers_approve() -> BranchAuthorization {
    let rights = Rights::of(&[Ability::Read, Ability::Write, APPROVE, Ability::Protect]);
    let rule = PathRule::allow(rights)
        .hop(Hop::out::<SubmittedBy>())
        .hop(Hop::back::<Manages>());
    BranchAuthorization::all_from(RebacPolicy::new().path(rule))
}

worth_program! {
    pub struct Org;
    name: "org.chart",
    resources: [OrgHooks],
    declare: [Employee, Team, Expense, OrgAbility, Organize, PlaceBefore, ApproveExpense, Expenses, Manages, SubmittedBy],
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
        .provide(OrgHooks::default())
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

/// Runs a declared action on `Org`.
pub fn organize(session: &Session<Org>, input: Organize) -> Result<OrgResult, Error> {
    session.act_ephemeral(input)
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
    let res = organize(
        &hr,
        Organize {
            batch: OrgOps {
                ops: vec![
                    OrgOp::PlaceEmployee {
                        scope: None,
                        who_bytes: ada.to_le_bytes(),
                        name: text("ada"),
                    },
                    OrgOp::PlaceEmployee {
                        scope: None,
                        who_bytes: bob.to_le_bytes(),
                        name: text("bob"),
                    },
                    OrgOp::InsertExpense {
                        scope: None,
                        amount: 40,
                        approved: false,
                    },
                    OrgOp::SubmitLastExpenseByLastEmployee,
                ],
            },
        },
    )
    .unwrap();
    Chart {
        home,
        hr,
        ada: res.employees[0],
        bob: res.employees[1],
        expense: res.expenses[0],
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
        let op = if managing {
            OrgOp::RelateManages {
                manager: self.ada,
                report: self.bob,
            }
        } else {
            OrgOp::UnrelateManages {
                manager: self.ada,
                report: self.bob,
            }
        };
        organize(
            &self.hr,
            Organize {
                batch: OrgOps { ops: vec![op] },
            },
        )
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
            .act(ApproveExpense {
                expense: self.expense,
            })
            .map_err(worth_query_host::Error::from)
            .map(drop)
    }
}
