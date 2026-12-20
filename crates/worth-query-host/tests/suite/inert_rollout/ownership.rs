//! Landing an ownership edit may change the reviewer's permission to
//! reveal a vault's existing PIN without changing the PIN itself.
use super::super::fixture::{grant, text, Folder, Vault, HOME};
use super::*;
use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, SecretField,
    WorthAction, WorthRelation, WorthSchema,
};
use worth_query_host::{
    CursorKey, Home, HomeConfig, KmsScope, LandingOutcome, LandingRequest, LocalKmsProvider,
    ScopeKey, Seal,
};

#[derive(WorthSchema)]
#[worth(entity = "vault.locker", disclosed_with = Vault)]
pub struct Locker {
    pub parent: EntityRef<Vault>,
    pub label: BoundedString<32>,
    pub pin: Option<SecretField<BoundedString<32>>>,
}

#[derive(WorthSchema)]
#[worth(relation = "vault.owner", from = Vault, to = Folder, cross_context)]
pub struct Owner;

#[derive(WorthAction)]
#[worth(action = "vault.edit", writes(Vault, Locker, Folder, Owner))]
pub struct EditVault {}

worth_program! {
    pub struct Vaults;
    name: "vaults",
    entities: [Vault, Locker, Folder],
    relations: [Owner],
    actions: [EditVault],
    authorization: BranchAuthorization::all_from(RebacPolicy::new().inherit_through(Owner::RELATION.kind())),
}

fn home() -> Home<Vaults> {
    let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]));
    Home::<Vaults>::open(RamMedia::new(&RamDisk::new()), config)
        .unwrap()
        .0
}

#[derive(Clone, Copy)]
enum Change {
    AddOwner,
    RemoveOwner,
    Move,
}

fn land(change: Change, diverge: bool, production: bool) {
    let gain = !matches!(change, Change::RemoveOwner);
    let home = home();
    let who = principal(&home, "editor", OWNER);
    let session = home.session(who).unwrap();
    let ((locker, parent, folder), _) = session
        .act::<EditVault, _>(Run::Fresh, who, None, |w| {
            let folder = w.insert(Folder {
                label: text("owner"),
            })?;
            let parent = w.insert(Vault {
                label: text("container"),
                pin: None,
                drawing: None,
            })?;
            let locker = w.insert(Locker {
                parent,
                label: text("before"),
                pin: None,
            })?;
            if matches!(change, Change::RemoveOwner) {
                w.relate::<Owner>(parent, folder)?;
            }
            Ok((locker, parent, folder))
        })
        .and_then(Acted::executed)
        .unwrap();
    let destination = ScopeKey::__from_raw_storage(1);
    grant(
        &home,
        ("destination", who),
        OWNER,
        GrantTarget::Scope(destination),
    );
    grant(
        &home,
        ("reveal", who),
        &[Ability::Reveal],
        if matches!(change, Change::Move) {
            GrantTarget::Scope(destination)
        } else {
            GrantTarget::Entity(folder.id())
        },
    );
    let keys = LocalKmsProvider::from_master_key([5; 32]);
    let scope = KmsScope::new("vault").unwrap();
    session
        .act::<EditVault, _>(Run::Fresh, locker.id(), None, |w| {
            w.seal(locker, Locker::PIN, &text("1234"), (&keys, &scope))
        })
        .and_then(Acted::executed)
        .unwrap();

    let branches = session.branches();
    let target = home.fork_environment(&session, "target").unwrap();
    let source = if production {
        MAIN
    } else {
        home.fork_environment(&session, "source").unwrap()
    };
    branches.switch(source).unwrap();
    session
        .act::<EditVault, _>(Run::Fresh, locker.id(), None, |w| {
            // The directory move reprojects the PIN aspect even though
            // the typed label write occupies a separate aspect.
            w.move_scope(parent, destination)?;
            match change {
                Change::AddOwner => {
                    w.relate::<Owner>(parent, folder)?;
                }
                Change::RemoveOwner => {
                    w.unrelate::<Owner>(parent, folder)?;
                }
                Change::Move => {}
            }
            w.set(locker, Locker::LABEL, text("after"))
        })
        .and_then(Acted::executed)
        .unwrap();
    branches.switch(target).unwrap();
    if diverge {
        session
            .act::<EditVault, _>(Run::Fresh, folder.id(), None, |w| {
                w.set(folder, Folder::LABEL, text("target"))
            })
            .and_then(Acted::executed)
            .unwrap();
    }
    let revealable = || {
        matches!(
            session.pin().unwrap().view(locker).unwrap().pin.seal(),
            Seal::Revealable(_)
        )
    };
    assert_eq!(revealable(), !gain);
    let request = LandingRequest {
        source,
        resolutions: Default::default(),
    };
    let review = branches
        .preview_merge(source, request.resolutions.as_ref())
        .unwrap();
    assert_eq!(review.fast_forward(), !diverge);
    let pin = review
        .landed_values()
        .unwrap()
        .iter()
        .find(|row| row.entity == locker.id() && row.field == "pin")
        .unwrap();
    assert_eq!(pin.before.is_some(), !gain);
    assert_eq!(pin.after.is_some(), gain);
    assert_eq!(
        branches
            .readiness_for(source, request.resolutions.as_ref(), who)
            .unwrap(),
        *review.readiness()
    );
    let outcome = branches.try_land(&request).unwrap();
    assert!(matches!(outcome, LandingOutcome::Landed { .. }));
    assert_eq!(revealable(), gain);
}

#[test]
fn reviews_and_landing_follow_inherited_reveal_across_ownership_edits() {
    for change in [Change::AddOwner, Change::RemoveOwner] {
        for diverge in [false, true] {
            for production in [false, true] {
                land(change, diverge, production);
            }
        }
    }
}

#[test]
fn moving_a_co_disclosed_locker_can_reveal_its_unchanged_pin() {
    for diverge in [false, true] {
        land(Change::Move, diverge, false);
    }
}

#[test]
fn visible_pin_insertion_replacement_and_clear_still_require_a_production_source() {
    let home = home();
    let who = principal(&home, "editor", &[OWNER, &[Ability::Reveal]].concat());
    let session = home.session(who).unwrap();
    let (vault, _) = session
        .act::<EditVault, _>(Run::Fresh, who, None, |w| {
            w.insert(Vault {
                label: text("row"),
                pin: None,
                drawing: None,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    let keys = LocalKmsProvider::from_master_key([5; 32]);
    let scope = KmsScope::new("vault").unwrap();
    let branches = session.branches();
    for (name, value) in [
        ("one", Some("1234")),
        ("two", Some("5678")),
        ("clear", None),
    ] {
        let target = branches.create(&format!("before-{name}")).unwrap();
        session
            .act::<EditVault, _>(Run::Fresh, vault.id(), None, |w| match value {
                Some(pin) => w.seal(vault, Vault::PIN, &text(pin), (&keys, &scope)),
                None => w.clear(vault, Vault::PIN),
            })
            .and_then(Acted::executed)
            .unwrap();
        let source = branches.create(name).unwrap();
        branches.switch(target).unwrap();
        let plan = None;
        let preview = branches.preview_merge(source, plan);
        assert!(
            matches!(preview, Err(worth_query_host::Error::Relational(ref error))
            if matches!(**error, worth_relational::Error::EffectPosture { .. })),
            "the inert source must refuse {name}"
        );
        branches.preview_merge(MAIN, plan).unwrap();
        branches.switch(MAIN).unwrap();
    }
}
