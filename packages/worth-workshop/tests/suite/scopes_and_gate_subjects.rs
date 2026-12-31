//! A facade-only parts catalog. Grants and keyed references survive reopening.
use std::sync::Arc;
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityRef, Landing, RebacPolicy, Rights, ScopeKey,
    ScopeRows, Timestamp, Violation, WorthBranch, WorthEntity, WorthKey, WorthPolicy,
};
use worth_query_host::{Draft, Error, Grant, GrantTarget, Home, HomeId, Run, SnapshotRead, MAIN};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(name = "catalog.part_key", version = 1, life = owner)]
pub struct PartKey(pub u64);

#[derive(WorthEntity)]
#[worth(name = "catalog.part", keyed = PartKey)]
pub struct Part {
    pub complete: bool,
}

#[worth_query_host::action(name = "catalog.insert_parts", writes(Part))]
pub fn insert_parts(d: &mut Draft<'_, Catalog, InsertParts>) -> Result<(), Error> {
    let scopes = [
        ScopeKey::DEFAULT,
        ScopeKey::named("commercial"),
        ScopeKey::derived("vendor", b"42"),
    ];
    for scope in scopes {
        if scope != ScopeKey::DEFAULT {
            d.in_scope(scope);
        }
        let row = d.insert_keyed(&PartKey(42), Part { complete: true })?;
        assert_eq!(row, EntityRef::keyed(scope, &PartKey(42))?);
    }
    Ok(())
}

#[worth_query_host::action(name = "catalog.mark_incomplete", subject = part, writes(Part::COMPLETE))]
pub fn mark_incomplete(
    d: &mut Draft<'_, Catalog, MarkIncomplete>,
    part: EntityRef<Part>,
) -> Result<(), Error> {
    d.set(part, Part::COMPLETE, false)
}

#[worth_query_decl::gate(
    name = "catalog.complete",
    on = Part,
    scope = changed,
    reasons("incomplete")
)]
pub fn complete(_: &Landing, rows: ScopeRows<'_, Part>) -> Result<(), Violation> {
    for row in rows.iter().filter(|row| row.exists()) {
        if !row.get(Part::COMPLETE)? {
            return Err(Violation::with_subject("incomplete", row.id()));
        }
    }
    Ok(())
}

#[derive(WorthPolicy)]
#[worth(name = "catalog.ready", gates(Complete))]
pub struct Ready;

#[derive(WorthBranch)]
#[worth(name = "main", policy = Ready)]
pub struct Main;

worth_program! {
    pub struct Catalog;
    name: "catalog",
    declare: [Part, InsertParts, MarkIncomplete, Main, Ready],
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
        .act(Run::fresh(InsertParts {}))?
        .executed()?;
    home.close()?;
    drop(home);
    let home = open(&disk)?;
    let session = home.session(clerk)?;
    for scope in scopes {
        let row = EntityRef::<Part>::keyed(scope, &PartKey(42))?;
        let denied = session.act(Run::fresh(MarkIncomplete { part: row }));
        let spec = denied.err().ok_or("incomplete part landed")?.spec();
        assert_eq!(
            (spec.gate_reason, spec.gate_subject),
            (Some("incomplete"), Some(row.id()))
        );
        assert!(session.pin()?.view(row)?.complete);
    }
    Ok(())
}
