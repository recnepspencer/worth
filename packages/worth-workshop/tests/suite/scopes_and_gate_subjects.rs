//! A facade-only parts catalog. Grants and keyed references survive reopening.
use std::sync::Arc;
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, BranchGateDecl, BranchPolicyDecl, EntityRef,
    Landing, RebacPolicy, Rights, Scope, ScopeKey, ScopeRows, Timestamp, Violation, WorthAction,
    WorthBranch, WorthBranchPolicy, WorthEntity, WorthGate,
};
use worth_query_host::{Error, Grant, GrantTarget, Home, HomeId, Run, SnapshotRead, MAIN};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};

#[derive(WorthEntity)]
#[worth(name = "catalog.part")]
pub struct Part {
    pub complete: bool,
}

#[derive(WorthAction)]
#[worth(name = "catalog.file", writes(Part))]
pub struct File {}

pub struct Complete;
impl WorthGate for Complete {
    const NAME: &'static str = "catalog.complete";
    const REASONS: &'static [&'static str] = &["incomplete"];
    type Entity = Part;

    fn prepare_scope(_: &Landing) -> Scope<Part> {
        Scope::changed()
    }

    fn check(_: &Landing, _: &Scope<Part>, rows: ScopeRows<'_, Part>) -> Result<(), Violation> {
        for row in rows.iter().filter(|row| row.exists()) {
            if !row.get(Part::COMPLETE)? {
                return Err(Violation::with_subject("incomplete", row.id()));
            }
        }
        Ok(())
    }
}

pub struct Ready;
impl WorthBranchPolicy for Ready {
    const POLICY: BranchPolicyDecl =
        BranchPolicyDecl::new("catalog.ready", &[BranchGateDecl::of::<Complete>()], &[]);
}

#[derive(WorthBranch)]
#[worth(name = "main", policy = Ready)]
pub struct Main;

worth_program! {
    pub struct Catalog;
    name: "catalog", entities: [Part], actions: [File],
    branches: [Main], policies: [Ready],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Result<Home<Catalog>, Error> {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1)));
    let config = HomeConfig::new(HomeId::from_bytes([8; 16]), clock, CursorKey::new([4; 32]));
    Ok(
        worth_query_open::HomeBuilder::<Catalog>::new(RamMedia::new(disk), config)
            .open()?
            .0,
    )
}

#[test]
fn scoped_grants_reopen_and_a_refusal_names_the_exact_part(
) -> Result<(), Box<dyn std::error::Error>> {
    let disk = RamDisk::new();
    let home = open(&disk)?;
    let clerk = home.govern(|tx| tx.set_principal(b"clerk", true))?.0;
    let scopes = [
        ScopeKey::DEFAULT,
        ScopeKey::named("commercial"),
        ScopeKey::derived("vendor", b"42"),
    ];
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"main"),
            clerk,
            Rights::of(&[Ability::Enter, Ability::Commit]),
            GrantTarget::Branch(MAIN),
        ))
    })?;
    for scope in scopes {
        let id = worth_query_host::grant_named(&scope.get().to_le_bytes());
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                id,
                clerk,
                Rights::of(&[Ability::Read, Ability::Write]),
                GrantTarget::Scope(scope),
            ))
        })?;
    }
    home.session(clerk)?
        .act(Run::fresh(clerk, File {}), |d, _| {
            for scope in scopes {
                if scope != ScopeKey::DEFAULT {
                    d.in_scope(scope);
                }
                let row = d.insert_keyed(b"42", Part { complete: true })?;
                assert_eq!(row, EntityRef::keyed(scope, b"42"));
            }
            Ok(())
        })?
        .executed()?;
    home.close()?;
    drop(home);
    let home = open(&disk)?;
    let session = home.session(clerk)?;
    for scope in scopes {
        let row = EntityRef::<Part>::keyed(scope, b"42");
        let denied = session.act(Run::fresh(clerk, File {}), |d, _| {
            d.set(row, Part::COMPLETE, false)
        });
        let spec = denied.err().ok_or("incomplete part landed")?.spec();
        assert_eq!(
            (spec.gate_reason, spec.gate_subject),
            (Some("incomplete"), Some(row.id()))
        );
        assert!(session.pin()?.view(row)?.complete);
    }
    Ok(())
}
