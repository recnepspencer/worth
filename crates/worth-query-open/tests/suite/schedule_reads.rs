//! A scheduled handler reads what its definer may see now and writes from
//! it: a recurrence stored as template rows, found by a declared query and
//! copied each period. The firing is an ordinary commit: disclosed to the
//! definer, checked against the program's invariants, refused whole, and
//! fenced on every row of the table its query scanned.

use std::sync::Arc;
use std::time::Duration;
use worth_query_ops::OpsCommittedExt;
use worth_query_ops::OpsDraftExt;

use worth_query_decl::lowering::{ChangedKey, WorthInvariant};
use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, RebacPolicy, Scope, ScopeRows, Violation,
    WorthAction, WorthEntity, WorthQuery,
};
use worth_query_host::{Acted, Error, Home, Run, Session, SnapshotRead, TickSpan, MAIN};
use worth_query_open::{HomeConfig, ManualClock, RamDisk, RamMedia};
use worth_query_ops::{MissedTicks, Temporal};

use super::fixture::{clock, grant, principal, text, EDITED_ELSEWHERE, EDITOR, HOME};

/// A recurring task, stored as data.
#[derive(WorthEntity)]
#[worth(name = "day.template")]
pub struct Template {
    pub title: BoundedString<32>,
    pub active: bool,
}

#[derive(WorthEntity)]
#[worth(name = "day.task")]
pub struct Task {
    pub title: BoundedString<32>,
    pub period: u64,
}

#[derive(WorthQuery)]
#[worth(name = "day.templates", from = Template, ability = Read)]
pub struct Templates {
    pub active: bool,
}

#[derive(WorthQuery)]
#[worth(name = "day.tasks", from = Task, ability = Read, order_by(period, title))]
pub struct Tasks;

/// Keeps the templates and defines the recurrence.
#[derive(WorthAction)]
#[worth(name = "day.plan", writes(Template, Task))]
pub struct PlanDay {}

/// What the recurrence does each period: copy every active template.
#[derive(WorthAction)]
#[worth(name = "day.recur", writes(Task))]
pub struct Recur {}

/// At most four tasks in all.
pub struct TaskCeiling;

impl ::worth_query_decl::__macro::WorthDeclaration for TaskCeiling {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthInvariant for TaskCeiling {
    const NAME: &'static str = "day.task_ceiling";
    type Entity = Task;

    fn prepare_scope(_: ChangedKey<'_, Task>) -> Scope<Task> {
        Scope::table()
    }

    fn check(_: &Scope<Task>, rows: ScopeRows<'_, Task>) -> Result<(), Violation> {
        let count = rows.iter().count();
        match count <= 4 {
            true => Ok(()),
            false => Err(Violation::new(format!("{count} tasks"))),
        }
    }
}

worth_program! {
    pub struct Day;
    name: "day.core",



    declare: [TaskCeiling, Template, Task, PlanDay, Recur, Templates, Tasks],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// A home whose recurrence copies every active template its definer may
/// see; the planner's session, and the clock that drives it.
fn day() -> (Home<Day>, Session<Day>, Arc<ManualClock>) {
    let clock = clock();
    let config = HomeConfig::new(
        HOME,
        clock.clone(),
        worth_query_open::CursorKey::new([7; 32]),
    );
    let builder = worth_query_open::HomeBuilder::<Day>::new(RamMedia::new(&RamDisk::new()), config);
    let (home, _) = builder
        .bind_schedule::<Recur>(|w, occurrence| {
            let templates = w.query(Templates { active: true })?;
            for row in templates.rows() {
                let title = row.value(Template::TITLE)?.present();
                let title = title.ok_or_else(|| {
                    worth_query_runtime::error_from_inner(
                        worth_query_runtime::ErrorInner::Withheld { field: "title" },
                    )
                })?;
                let period = occurrence.ordinal();
                w.insert(Task { title, period })?;
            }
            Ok(())
        })
        .open()
        .unwrap();
    let planner = home.session(principal(&home, "planner", EDITOR)).unwrap();
    (home, planner, clock)
}

fn plan<R>(
    session: &Session<Day>,
    mut write: impl FnMut(&mut worth_query_host::Draft<'_, Day, PlanDay>) -> Result<R, Error>,
) -> R {
    let principal = session.principal();
    let acted = session.act(Run::fresh(principal, PlanDay {}), |draft, _| write(draft));
    acted.and_then(Acted::executed).unwrap().0
}

/// Defines the recurrence, every second, and activates it.
fn recur_every_second(home: &Home<Day>, session: &Session<Day>) {
    let period = TickSpan::new(1_000_000).unwrap();
    let every = Temporal::Interval {
        period,
        missed: MissedTicks::CollapseToOne,
    };
    plan(session, |w| w.schedule::<Recur>(b"recur", every));
    assert!(
        worth_query_ops::OpsHome::new(home)
            .tick_schedules(MAIN)
            .unwrap()
            .is_empty(),
        "activated, not due"
    );
}

fn template(title: &str, active: bool) -> Template {
    Template {
        title: text(title),
        active,
    }
}

/// Every task, as `(period, title)`, in that order.
fn tasks(session: &Session<Day>) -> Vec<(u64, String)> {
    let page = session.pin().unwrap().query(Tasks).unwrap();
    (page.rows().iter())
        .map(|row| {
            let period = row.value(Task::PERIOD).unwrap().present().unwrap();
            let title = row.value(Task::TITLE).unwrap().present().unwrap();
            (period, title.as_str().to_owned())
        })
        .collect()
}

fn titled(period: u64, titles: &[&str]) -> Vec<(u64, String)> {
    titles
        .iter()
        .map(|title| (period, (*title).to_owned()))
        .collect()
}

#[test]
fn each_firing_copies_the_templates_as_they_stand_when_it_fires() {
    let (home, planner, clock) = day();
    let gym = plan(&planner, |w| {
        w.insert(template("water plants", true))?;
        let gym = w.insert(template("gym", true))?;
        w.insert(template("taxes", false))?;
        Ok(gym)
    });
    recur_every_second(&home, &planner);
    clock.advance(Duration::from_secs(1)).unwrap();
    let fired = worth_query_ops::OpsHome::new(&home)
        .tick_schedules(MAIN)
        .unwrap();
    assert_eq!(fired.len(), 1);
    assert!(fired[0].refused.is_none());
    assert_eq!(tasks(&planner), titled(1, &["gym", "water plants"]));
    // The next firing reads the templates as they are then.
    plan(&planner, |w| w.set(gym, Template::ACTIVE, false));
    clock.advance(Duration::from_secs(1)).unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .tick_schedules(MAIN)
            .unwrap()
            .len(),
        1
    );
    let mut expected = titled(1, &["gym", "water plants"]);
    expected.extend(titled(2, &["water plants"]));
    assert_eq!(tasks(&planner), expected);
}

#[test]
fn a_firing_reads_only_the_rows_its_definer_may_see() {
    let (home, planner, clock) = day();
    // An administrator keeps a template in a scope the planner holds
    // nothing on.
    let admin = principal(&home, "admin", EDITOR);
    let elsewhere = EDITED_ELSEWHERE[0];
    grant(
        &home,
        ("admin elsewhere", admin),
        EDITOR,
        worth_query_host::GrantTarget::Scope(elsewhere),
    );
    let admin = home.session(admin).unwrap();
    plan(&admin, |w| {
        w.in_scope(elsewhere)
            .insert(template("audit", true))
            .map(drop)
    });
    plan(&planner, |w| w.insert(template("stretch", true)).map(drop));
    recur_every_second(&home, &planner);
    clock.advance(Duration::from_secs(1)).unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .tick_schedules(MAIN)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(tasks(&planner), titled(1, &["stretch"]));
    assert_eq!(tasks(&admin), titled(1, &["stretch"]));
}

#[test]
fn a_firing_an_invariant_refuses_lands_nothing_and_fires_again() {
    let (home, planner, clock) = day();
    let keep = plan(&planner, |w| {
        let keep = w.insert(template("read", true))?;
        w.insert(template("write", true))?;
        w.insert(template("rest", true))?;
        Ok(keep)
    });
    recur_every_second(&home, &planner);
    clock.advance(Duration::from_secs(1)).unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .tick_schedules(MAIN)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(tasks(&planner).len(), 3);
    // Three more would make six: the whole firing is refused.
    let head = planner.pin().unwrap().commit();
    clock.advance(Duration::from_secs(1)).unwrap();
    let refused = worth_query_ops::OpsHome::new(&home)
        .tick_schedules(MAIN)
        .unwrap_err();
    assert!(
        matches!(refused, ref __e if __e.category() == worth_query_host::ErrorKind::Invariant),
        "{refused:?}"
    );
    assert_eq!(planner.pin().unwrap().commit(), head, "nothing landed");
    assert_eq!(tasks(&planner).len(), 3);
    let now = worth_query_ops::OpsHome::new(&home)
        .next_wake(MAIN)
        .unwrap()
        .unwrap();
    assert!(
        worth_query_ops::OpsHome::new(&home)
            .tick_schedules(MAIN)
            .is_err(),
        "still due, still refused"
    );
    // Once only one template is active, the same occurrence fires.
    plan(&planner, |w| {
        for row in w.query(Templates { active: true })?.rows() {
            let id = row.id()?;
            if id != keep {
                w.set(id, Template::ACTIVE, false)?;
            }
        }
        Ok(())
    });
    let fired = worth_query_ops::OpsHome::new(&home)
        .tick_schedules(MAIN)
        .unwrap();
    assert_eq!(fired.len(), 1);
    assert_eq!(fired[0].occurrence.tick(), now);
    assert_eq!(tasks(&planner).len(), 4);
}

#[test]
fn expiry_after_a_field_read_leaves_the_same_occurrence_due() {
    use worth_query_decl::{Rights, Timestamp};
    use worth_query_host::{Grant, GrantTarget};
    use worth_relational::ConflictReason;
    let clock = clock();
    let during = clock.clone();
    let config = HomeConfig::new(
        HOME,
        clock.clone(),
        worth_query_open::CursorKey::new([7; 32]),
    );
    let (home, _) =
        worth_query_open::HomeBuilder::<Day>::new(RamMedia::new(&RamDisk::new()), config)
            .bind_schedule::<Recur>(move |w, occurrence| {
                let templates = w.query(Templates { active: true })?;
                for row in templates.rows() {
                    let title = w.read_field(row.id()?, Template::TITLE)?.unwrap();
                    w.insert(Task {
                        title,
                        period: occurrence.ordinal(),
                    })?;
                    during.advance(Duration::from_millis(500)).unwrap();
                }
                Ok(())
            })
            .open()
            .unwrap();
    let author = principal(&home, "author", EDITOR);
    let definer = principal(&home, "definer", EDITOR);
    let scope = EDITED_ELSEWHERE[0];
    grant(
        &home,
        ("author elsewhere", author),
        EDITOR,
        GrantTarget::Scope(scope),
    );
    plan(&home.session(author).unwrap(), |w| {
        w.in_scope(scope).insert(template("expires", true))
    });
    let temporary = Grant::allow(
        worth_query_host::grant_named(b"temporary"),
        definer,
        Rights::of(super::fixture::VIEWER),
        GrantTarget::Scope(scope),
    )
    .expiring_at(Timestamp::from_unix_micros(2_500_000));
    home.govern(|tx| tx.grant(&temporary)).unwrap();
    let planner = home.session(definer).unwrap();
    recur_every_second(&home, &planner);
    clock.advance(Duration::from_secs(1)).unwrap();
    let head = planner.pin().unwrap().commit();
    let error = worth_query_ops::OpsHome::new(&home)
        .tick_schedules(MAIN)
        .unwrap_err();
    assert!(
        matches!(worth_query_runtime::error_inner(&error), worth_query_runtime::ErrorInner::Relational(inner)
        if matches!(**inner, worth_relational::Error::Conflict(ConflictReason::ReadSetChanged))),
        "{error:?}"
    );
    assert_eq!(planner.pin().unwrap().commit(), head);
    let fired = worth_query_ops::OpsHome::new(&home)
        .tick_schedules(MAIN)
        .unwrap();
    assert_eq!(fired.len(), 1);
    // The tick is the current time on retry. The ordinal identifies the firing.
    assert_eq!(fired[0].occurrence.ordinal(), 1);
    assert!(fired[0].refused.is_none());
    assert!(tasks(&planner).is_empty());
}

#[test]
fn an_attempt_whose_query_scanned_a_table_runs_again_when_a_commit_adds_to_it() {
    let (home, planner, _) = day();
    plan(&planner, |w| w.insert(template("one", true)).map(drop));
    let other = home.session(planner.principal()).unwrap();
    let mut first = true;
    let acted = planner.act(Run::fresh(planner.principal(), PlanDay {}), |w, _| {
        let seen = w.query(Templates { active: true })?.rows().len();
        if std::mem::take(&mut first) {
            // Another commit lands a template the query would now find.
            plan(&other, |w| w.insert(template("two", true)).map(drop));
        }
        w.insert(Task {
            title: text("count"),
            period: u64::try_from(seen).unwrap(),
        })
    });
    let (_, committed) = acted.and_then(Acted::executed).unwrap();
    assert_eq!(
        committed.attempts(),
        2,
        "the scan was moved, so the write ran again"
    );
    assert_eq!(tasks(&planner), titled(2, &["count"]));
}
