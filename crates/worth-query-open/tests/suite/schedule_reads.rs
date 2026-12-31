//! A scheduled handler reads what its definer may see now and writes from
//! it: a recurrence stored as template rows, found by a declared query and
//! copied each period. The firing is an ordinary commit: disclosed to the
//! definer, checked against the program's invariants, refused whole, and
//! fenced on every row of the table its query scanned.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use worth_query_ops::OpsCommittedExt;
use worth_query_ops::OpsDraftExt;

use worth_query_decl::lowering::{ChangedKey, WorthInvariant};
use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityId, EntityRef, RebacPolicy, Scope,
    ScopeKey, ScopeRows, Violation, WorthEntity, WorthQuery,
};
use worth_query_host::{
    Acted, Draft, Error, Home, InstalledAction, Run, Session, SnapshotRead, TickSpan, MAIN,
};
use worth_query_open::{HomeConfig, ManualClock, RamDisk, RamMedia};
use worth_query_ops::{MissedTicks, Occurrence, Temporal};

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

#[derive(Clone, Default)]
pub struct DayHooks {
    pub advance_on_recur: Option<Arc<ManualClock>>,
    pub first_scan: Arc<AtomicBool>,
    pub race_insert: Arc<Mutex<Option<(Home<Day>, EntityId)>>>,
}

#[worth_query_host::action(name = "day.insert_template", writes(Template))]
pub fn insert_template(
    w: &mut Draft<'_, Day, InsertTemplate>,
    scope: Option<ScopeKey>,
    title: BoundedString<32>,
    active: bool,
) -> Result<EntityRef<Template>, Error> {
    let row = Template { title, active };
    match scope {
        Some(s) => w.in_scope(s).insert(row),
        None => w.insert(row),
    }
}

#[worth_query_host::action(name = "day.seed_three_templates", writes(Template))]
pub fn seed_three_templates(
    w: &mut Draft<'_, Day, SeedThreeTemplates>,
    first: BoundedString<32>,
    second: BoundedString<32>,
    third: BoundedString<32>,
    third_active: bool,
) -> Result<(EntityRef<Template>, EntityRef<Template>), Error> {
    let a = w.insert(Template {
        title: first,
        active: true,
    })?;
    let b = w.insert(Template {
        title: second,
        active: true,
    })?;
    w.insert(Template {
        title: third,
        active: third_active,
    })?;
    Ok((a, b))
}

#[worth_query_host::action(name = "day.set_template_active", writes(Template))]
pub fn set_template_active(
    w: &mut Draft<'_, Day, SetTemplateActive>,
    template: EntityRef<Template>,
    active: bool,
) -> Result<(), Error> {
    w.set(template, Template::ACTIVE, active)
}

#[worth_query_host::action(name = "day.deactivate_except", writes(Template))]
pub fn deactivate_except(
    w: &mut Draft<'_, Day, DeactivateExcept>,
    keep: EntityRef<Template>,
) -> Result<(), Error> {
    for row in w.query(Templates { active: true })?.rows() {
        let id = row.id()?;
        if id != keep {
            w.set(id, Template::ACTIVE, false)?;
        }
    }
    Ok(())
}

#[worth_query_host::action(name = "day.schedule_recur", writes(Template, Task))]
pub fn schedule_recur(w: &mut Draft<'_, Day, ScheduleRecur>) -> Result<(), Error> {
    let period = TickSpan::new(1_000_000).unwrap();
    let every = Temporal::Interval {
        period,
        missed: MissedTicks::CollapseToOne,
    };
    w.schedule::<Recur>(b"recur", every)?;
    Ok(())
}

#[worth_query_host::action(name = "day.count_templates_into_task", reads(Template), writes(Task), with = DayHooks)]
pub fn count_templates_into_task(
    w: &mut Draft<'_, Day, CountTemplatesIntoTask>,
    hooks: &DayHooks,
) -> Result<EntityRef<Task>, Error> {
    let seen = w.query(Templates { active: true })?.rows().len();
    if hooks.first_scan.swap(false, Ordering::SeqCst) {
        let trigger = hooks.race_insert.lock().unwrap().clone();
        if let Some((home, who)) = trigger {
            let other = home.session(who).unwrap();
            act(
                &other,
                InsertTemplate {
                    scope: None,
                    title: text("two"),
                    active: true,
                },
            );
        }
    }
    w.insert(Task {
        title: text("count"),
        period: u64::try_from(seen).unwrap(),
    })
}

/// What the recurrence does each period: copy every active template.
#[worth_query_host::action(name = "day.recur", reads(Template), writes(Task), schedule, with = DayHooks)]
pub fn recur(
    w: &mut Draft<'_, Day, Recur>,
    hooks: &DayHooks,
    occurrence: &Occurrence,
) -> Result<(), Error> {
    let templates = w.query(Templates { active: true })?;
    if let Some(clock) = &hooks.advance_on_recur {
        for row in templates.rows() {
            let title = w.read_field(row.id()?, Template::TITLE)?.unwrap();
            w.insert(Task {
                title,
                period: occurrence.ordinal(),
            })?;
            clock.advance(Duration::from_millis(500)).unwrap();
        }
        return Ok(());
    }
    for row in templates.rows() {
        let title = row.value(Template::TITLE)?.present();
        let title = title.ok_or_else(|| {
            worth_query_runtime::error_from_inner(worth_query_runtime::ErrorInner::Withheld {
                field: "title",
            })
        })?;
        let period = occurrence.ordinal();
        w.insert(Task { title, period })?;
    }
    Ok(())
}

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
    resources: [DayHooks],



    declare: [
        TaskCeiling, Template, Task,
        InsertTemplate, SeedThreeTemplates, SetTemplateActive, DeactivateExcept, ScheduleRecur,
        CountTemplatesIntoTask, Recur,
        Templates, Tasks
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// A home whose recurrence copies every active template its definer may
/// see; the planner's session, and the clock that drives it.
fn day() -> (Home<Day>, Session<Day>, Arc<ManualClock>, DayHooks) {
    let hooks = DayHooks {
        advance_on_recur: None,
        first_scan: Arc::new(AtomicBool::new(true)),
        race_insert: Arc::new(Mutex::new(None)),
    };
    let clock = clock();
    let config = HomeConfig::new(
        HOME,
        clock.clone(),
        worth_query_open::CursorKey::new([7; 32]),
    );
    let builder = worth_query_open::HomeBuilder::<Day>::new(RamMedia::new(&RamDisk::new()), config);
    let (home, _) = builder
        .provide(hooks.clone())
        .bind_schedule::<Recur>()
        .open()
        .unwrap();
    let planner = home.session(principal(&home, "planner", EDITOR)).unwrap();
    (home, planner, clock, hooks)
}

fn act<A>(session: &Session<Day>, input: A) -> A::Output
where
    Day: worth_query_decl::lowering::Declares<worth_query_decl::lowering::Action, A>,
    A: InstalledAction<Day, Refusal = Error>
        + worth_query_decl::lowering::WorthAction<Basis = worth_query_decl::lowering::Latest>,
{
    session
        .act(Run::fresh(input))
        .and_then(Acted::executed)
        .unwrap()
        .0
}

/// Defines the recurrence, every second, and activates it.
fn recur_every_second(home: &Home<Day>, session: &Session<Day>) {
    act(session, ScheduleRecur {});
    assert!(
        worth_query_ops::OpsHome::new(home)
            .tick_schedules(MAIN)
            .unwrap()
            .is_empty(),
        "activated, not due"
    );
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
    let (home, planner, clock, _) = day();
    let (_, gym) = act(
        &planner,
        SeedThreeTemplates {
            first: text("water plants"),
            second: text("gym"),
            third: text("taxes"),
            third_active: false,
        },
    );
    recur_every_second(&home, &planner);
    clock.advance(Duration::from_secs(1)).unwrap();
    let fired = worth_query_ops::OpsHome::new(&home)
        .tick_schedules(MAIN)
        .unwrap();
    assert_eq!(fired.len(), 1);
    assert!(fired[0].refused.is_none());
    assert_eq!(tasks(&planner), titled(1, &["gym", "water plants"]));
    // The next firing reads the templates as they are then.
    act(
        &planner,
        SetTemplateActive {
            template: gym,
            active: false,
        },
    );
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
    let (home, planner, clock, _) = day();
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
    act(
        &admin,
        InsertTemplate {
            scope: Some(elsewhere),
            title: text("audit"),
            active: true,
        },
    );
    act(
        &planner,
        InsertTemplate {
            scope: None,
            title: text("stretch"),
            active: true,
        },
    );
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
    let (home, planner, clock, _) = day();
    let (keep, _) = act(
        &planner,
        SeedThreeTemplates {
            first: text("read"),
            second: text("write"),
            third: text("rest"),
            third_active: true,
        },
    );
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
    act(&planner, DeactivateExcept { keep });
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
    let hooks = DayHooks {
        advance_on_recur: Some(clock.clone()),
        first_scan: Arc::new(AtomicBool::new(true)),
        race_insert: Arc::new(Mutex::new(None)),
    };
    let config = HomeConfig::new(
        HOME,
        clock.clone(),
        worth_query_open::CursorKey::new([7; 32]),
    );
    let (home, _) =
        worth_query_open::HomeBuilder::<Day>::new(RamMedia::new(&RamDisk::new()), config)
            .provide(hooks)
            .bind_schedule::<Recur>()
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
    act(
        &home.session(author).unwrap(),
        InsertTemplate {
            scope: Some(scope),
            title: text("expires"),
            active: true,
        },
    );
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
    let (home, planner, _, hooks) = day();
    act(
        &planner,
        InsertTemplate {
            scope: None,
            title: text("one"),
            active: true,
        },
    );
    *hooks.race_insert.lock().unwrap() = Some((home.clone(), planner.principal()));
    let acted = planner.act(Run::fresh(CountTemplatesIntoTask {}));
    let (_, committed) = acted.and_then(Acted::executed).unwrap();
    assert_eq!(
        committed.attempts(),
        2,
        "the scan was moved, so the write ran again"
    );
    assert_eq!(tasks(&planner), titled(2, &["count"]));
}
