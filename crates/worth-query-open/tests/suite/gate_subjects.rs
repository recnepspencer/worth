//! A hidden earlier gate and lower ids must not select the explanation.
use worth_query_ops::OpsGovernanceTxExt;
mod swallowed_stops;

use super::fixture::{config, grant, principal, seeded, OWNER};
use worth_query_decl::lowering::{BranchGateDecl, BranchPolicyDecl, WorthBranchPolicy, WorthGate};
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityRef, Landing, PurposeId,
    RebacPolicy, Rights, Scope, ScopeKey, ScopeRows, Violation, WorthBranch, WorthEntity, WorthKey,
};
use worth_query_host::{Draft, Error, Grant, GrantTarget, Home, Run, Session, SnapshotRead, MAIN};
use worth_query_open::{RamDisk, RamMedia};

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(name = "parts.part_key", version = 1, life = owner)]
pub struct PartKey(pub BoundedString<32>);

fn pkey(s: &str) -> PartKey {
    PartKey(BoundedString::new(s).unwrap())
}

#[derive(WorthEntity)]
#[worth(name = "parts.part", keyed = PartKey)]
pub struct Part {
    pub state: i64,
}

struct Check<const EARLY: bool>;

impl<const EARLY: bool> WorthGate for Check<EARLY> {
    const NAME: &'static str = if EARLY {
        "parts.private"
    } else {
        "parts.ready"
    };
    const REASONS: &'static [&'static str] = &["private", "incomplete"];
    type Entity = Part;

    fn prepare_scope(_: &Landing) -> Scope<Part> {
        Scope::table()
    }

    fn check(_: &Landing, _: &Scope<Part>, rows: ScopeRows<'_, Part>) -> Result<(), Violation> {
        for row in rows.iter() {
            let tag = match row.get(Part::STATE)? {
                -1 => "private",
                1 if !EARLY => "incomplete",
                2 if !EARLY => "unlisted",
                3 if !EARLY => {
                    return Err(Violation::with_subject(
                        "incomplete",
                        EntityRef::<Part>::keyed(hidden(), &pkey("absent")).unwrap(),
                    ))
                }
                _ => continue,
            };
            return Err(Violation::with_subject(tag, row.id()));
        }
        Ok(())
    }
}

pub struct Ready;
const READY: BranchGateDecl = BranchGateDecl::of::<Check<false>>();
impl ::worth_query_decl::__macro::WorthDeclaration for Ready {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
impl WorthBranchPolicy for Ready {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new(
        "parts.policy",
        &[BranchGateDecl::of::<Check<true>>(), READY],
        &[],
    );
}

#[derive(WorthBranch)]
#[worth(name = "main", policy = Ready)]
pub struct Main;

#[worth_query_host::action(name = "parts.set_part_state", writes(Part::STATE))]
pub fn set_part_state(
    d: &mut Draft<'_, Parts, SetPartState>,
    row: EntityRef<Part>,
    value: i64,
) -> Result<(), Error> {
    d.set(row, Part::STATE, value)
}

#[worth_query_host::action(name = "parts.insert_part", writes(Part))]
pub fn insert_part(
    d: &mut Draft<'_, Parts, InsertPart>,
    key: BoundedString<32>,
    state: i64,
) -> Result<EntityRef<Part>, Error> {
    d.insert_keyed(&PartKey(key), Part { state })
}

#[worth_query_host::action(name = "parts.seed_hidden", writes(Part))]
pub fn seed_hidden(d: &mut Draft<'_, Parts, SeedHidden>, count: u32) -> Result<(), Error> {
    let target = visible();
    let keys = (0_u32..1000)
        .map(|i| pkey(&format!("h{i}")))
        .filter(|key| EntityRef::<Part>::keyed(hidden(), key).unwrap() < target)
        .take(count as usize);
    let mut inserted = 0;
    for key in keys {
        let row = d
            .in_scope(hidden())
            .insert_keyed(&key, Part { state: -1 })?;
        assert!(row < target);
        inserted += 1;
    }
    assert_eq!(inserted, count as usize);
    Ok(())
}

worth_program! {
    pub struct Parts;
    name: "parts",


    declare: [Ready, Main, Part, SetPartState, InsertPart, SeedHidden],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn hidden() -> ScopeKey {
    ScopeKey::derived("vendor", b"1")
}
fn visible() -> EntityRef<Part> {
    EntityRef::keyed(ScopeKey::DEFAULT, &pkey("visible")).unwrap()
}

fn world(count: usize) -> (Home<Parts>, Session<Parts>) {
    let home =
        worth_query_open::HomeBuilder::<Parts>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .unwrap()
            .0;
    let viewer = principal(&home, "viewer", OWNER);
    let admin = principal(&home, "admin", OWNER);
    grant(
        &home,
        ("vendor", admin),
        OWNER,
        GrantTarget::Scope(hidden()),
    );
    if count > 0 {
        seeded(&home, || {
            home.session(admin)
                .unwrap()
                .act(Run::fresh(SeedHidden {
                    count: count as u32,
                }))
                .unwrap()
                .executed()
                .unwrap();
        });
    }
    let session = home.session(viewer).unwrap();
    (home, session)
}

fn attempt(session: &Session<Parts>, state: i64) -> Result<(), Error> {
    session
        .act(Run::fresh(InsertPart {
            key: BoundedString::new("visible").unwrap(),
            state,
        }))?
        .executed()
        .map(drop)
}

fn bytes(error: Error) -> String {
    format!(
        "{error:?} | {error} | {:?} | {:?}",
        error.spec(),
        error.gate()
    )
}

fn denied() -> String {
    bytes(worth_query_runtime::error_from_inner(
        worth_query_runtime::ErrorInner::Authz(Box::new(worth_authz::Error::RowsOutOfReach {
            ability: Ability::Read,
            branch: MAIN,
            unreachable: 1,
        })),
    ))
}

#[test]
fn visible_failure_wins_over_earlier_hidden_rules_and_lower_ids() {
    let refuse = |count| {
        let (_home, session) = world(count);
        let error = attempt(&session, 1).unwrap_err();
        assert_eq!(error.gate().map(|g| g.gate()), Some(READY.id()));
        assert_eq!(error.spec().gate_reason, Some("incomplete"));
        assert_eq!(error.spec().gate_subject, Some(visible().id()));
        assert!(!session.pin().unwrap().exists(visible()).unwrap());
        bytes(error)
    };
    assert_eq!(refuse(0), refuse(5));
}

#[test]
fn hidden_only_is_the_uniform_read_denial() {
    for count in [1, 5] {
        let (_home, session) = world(count);
        assert_eq!(bytes(attempt(&session, 0).unwrap_err()), denied());
        assert!(!session.pin().unwrap().exists(visible()).unwrap());
    }
    for invalid in [2, 3] {
        let (_home, session) = world(0);
        assert_eq!(bytes(attempt(&session, invalid).unwrap_err()), denied());
    }
}

#[test]
fn purpose_grant_changes_only_what_the_mover_can_learn() {
    let (home, session) = world(1);
    let audit = PurposeId::new(7);
    home.govern(|tx| {
        tx.grant(
            &Grant::allow(
                worth_query_host::grant_named(b"audit"),
                session.principal(),
                Rights::of(&[Ability::Read]),
                GrantTarget::Scope(hidden()),
            )
            .for_purpose(audit),
        )
    })
    .unwrap();
    assert_eq!(bytes(attempt(&session, 0).unwrap_err()), denied());
    let reader = session.with_purpose(Some(audit));
    let spec = attempt(&reader, 0).unwrap_err().spec();
    assert_eq!(spec.gate_reason, Some("private"));
    assert!(reader
        .pin()
        .unwrap()
        .exists(EntityRef::<Part>::new(spec.gate_subject.unwrap()).unwrap())
        .unwrap());
}

#[test]
fn both_merge_paths_select_the_same_disclosed_subject() {
    for diverge in [false, true] {
        let (home, session) = world(5);
        let draft = session.branches().create("draft").unwrap();
        session.branches().switch(draft).unwrap();
        attempt(&session, 1).unwrap();
        session.branches().switch(MAIN).unwrap();
        if diverge {
            seeded(&home, || {
                session
                    .act(Run::fresh(InsertPart {
                        key: BoundedString::new("other").unwrap(),
                        state: 0,
                    }))
                    .unwrap()
                    .executed()
                    .unwrap();
            });
        }
        let error = session
            .branches()
            .merge_branch(draft, None, None)
            .unwrap_err();
        assert_eq!(error.spec().gate_subject, Some(visible().id()), "{error:?}");
        assert_eq!(error.spec().gate_reason, Some("incomplete"));
    }
}

#[test]
fn persisted_grants_round_trip_every_scope_namespace() {
    let disk = RamDisk::new();
    let open = || {
        worth_query_open::HomeBuilder::<Parts>::new(RamMedia::new(&disk), config())
            .open()
            .unwrap()
            .0
    };
    let home = open();
    let holder = principal(&home, "holder", OWNER);
    let scopes = [
        ScopeKey::DEFAULT,
        ScopeKey::named("commercial"),
        hidden(),
        ScopeKey::__from_raw_storage((1 << 63) + 42),
        ScopeKey::__from_raw_storage(u64::MAX - 64),
    ];
    for scope in scopes.iter().skip(1) {
        grant(
            &home,
            (&scope.get().to_string(), holder),
            OWNER,
            GrantTarget::Scope(*scope),
        );
    }
    home.close().unwrap();
    drop(home);
    let home = open();
    let grants = home.govern_read(|tx| tx.grants_held_by(holder)).unwrap();
    for scope in scopes {
        assert!(grants
            .iter()
            .any(|g| g.target() == GrantTarget::Scope(scope)));
    }
}

#[test]
fn rewinds_select_only_a_disclosed_failure_at_the_destination() {
    for state in [0, 1] {
        let (home, session) = world(5);
        seeded(&home, || {
            attempt(&session, state).unwrap();
            session
                .act(Run::fresh(InsertPart {
                    key: BoundedString::new("other").unwrap(),
                    state: 0,
                }))
                .unwrap()
                .executed()
                .unwrap();
        });
        let error = session
            .history()
            .undo(&session.branch_head().unwrap())
            .unwrap_err();
        if state == 0 {
            assert_eq!(bytes(error), denied());
        } else {
            assert_eq!(error.spec().gate_subject, Some(visible().id()), "{error:?}");
            assert_eq!(error.spec().gate_reason, Some("incomplete"));
        }
    }
    // Changing protection after an undo closes the in-place redo. Restore
    // the policy first, then rewind to a valid head on the governed line.
    let (home, session) = world(0);
    attempt(&session, 0).unwrap();
    seeded(&home, || {
        session
            .act(Run::fresh(SetPartState {
                row: visible(),
                value: 1,
            }))
            .unwrap()
            .executed()
            .unwrap();
    });
    session
        .history()
        .undo(&session.branch_head().unwrap())
        .unwrap();
    let error = session
        .history()
        .redo(&session.branch_head().unwrap())
        .unwrap_err();
    assert_eq!(error.spec().gate_subject, Some(visible().id()), "{error:?}");
    assert_eq!(error.spec().gate_reason, Some("incomplete"));
}

#[test]
fn revocation_before_release_withholds_the_gate_witness() {
    let answer = super::release_refusals::at_release(
        |clock| {
            let cfg = super::fixture::config_at(clock.clone());
            let home =
                worth_query_open::HomeBuilder::<Parts>::new(RamMedia::new(&RamDisk::new()), cfg)
                    .open()
                    .unwrap()
                    .0;
            let viewer = principal(&home, "viewer", OWNER);
            let session = home.session(viewer).unwrap();
            (home, session)
        },
        |(home, _)| {
            let home = home.clone();
            Box::new(move || {
                home.govern(|tx| {
                    tx.revoke(
                        GrantTarget::Scope(ScopeKey::DEFAULT),
                        worth_query_host::grant_named(b"viewer"),
                    )
                })
                .unwrap();
            })
        },
        |(_, viewer)| attempt(viewer, 1),
    );
    assert!(
        matches!(answer, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"),
        "{answer:?}"
    );
}
