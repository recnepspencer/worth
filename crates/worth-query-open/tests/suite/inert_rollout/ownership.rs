//! Landing an ownership edit may change the reviewer's permission to
//! reveal a vault's existing PIN without changing the PIN itself.
use super::super::fixture::{grant, text, Folder, Vault, HOME};
use super::*;
use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, ScopeKey, Seal,
    SecretField, WorthAction, WorthEntity, WorthRelation,
};
use worth_query_host::{Home, KmsScope, LandingOutcome, SnapshotRead};
use worth_query_open::{CursorKey, HomeConfig, LocalKmsProvider};
use worth_query_ops::{OpsConflictReviewExt, OpsSessionBranchesExt};

#[derive(WorthEntity)]
#[worth(name = "vault.locker", disclosed_with = Vault)]
pub struct Locker {
    pub parent: EntityRef<Vault>,
    pub label: BoundedString<32>,
    pub pin: Option<SecretField<BoundedString<32>>>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "vault.owner", from = Vault, to = Folder, cross_context)]
pub struct Owner;

#[derive(WorthAction)]
#[worth(name = "vault.edit", writes(Vault, Locker, Folder, Owner))]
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
    worth_query_open::HomeBuilder::<Vaults>::new(RamMedia::new(&RamDisk::new()), config)
        .open()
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
        .act(Run::fresh(who, EditVault {}), |w, _| {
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
        .act(Run::fresh(locker, EditVault {}), |w, _| {
            w.seal(locker, Locker::PIN, &text("1234"), (&keys, &scope))
        })
        .and_then(Acted::executed)
        .unwrap();

    let branches = session.branches();
    let target = worth_query_ops::OpsHome::new(&home)
        .fork_environment(&session, "target")
        .unwrap();
    let source = if production {
        MAIN
    } else {
        worth_query_ops::OpsHome::new(&home)
            .fork_environment(&session, "source")
            .unwrap()
    };
    branches.switch(source).unwrap();
    session
        .act(Run::fresh(locker, EditVault {}), |w, _| {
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
            .act(Run::fresh(folder, EditVault {}), |w, _| {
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

    use worth_query_ops::OpsReadinessExt;
    let before_pin = session.pin().unwrap();
    let review = branches
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    assert_eq!(review.fast_forward(), !diverge);
    let before_seal = matches!(
        before_pin.view(locker).unwrap().pin.seal(),
        Seal::Revealable(_)
    );
    let after_seal = review
        .with_candidate(|p| Ok(matches!(p.view(locker)?.pin.seal(), Seal::Revealable(_))))
        .unwrap();
    assert_eq!(before_seal, !gain);
    assert_eq!(after_seal, gain);
    assert_eq!(
        branches.readiness_for(&review, who).unwrap().details(),
        review.readiness().unwrap().details()
    );
    let outcome = review.commit(None, None).unwrap();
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
        .act(Run::fresh(who, EditVault {}), |w, _| {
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
            .act(Run::fresh(vault, EditVault {}), |w, _| match value {
                Some(pin) => w.seal(vault, Vault::PIN, &text(pin), (&keys, &scope)),
                None => w.set(vault, Vault::PIN, None),
            })
            .and_then(Acted::executed)
            .unwrap();
        let source = branches.create(name).unwrap();
        branches.switch(target).unwrap();
        let preview = branches.review(worth_query_host::ReviewTarget::Merge(source));
        assert!(
            matches!(preview, Err(ref __e) if __e.code() == "REL_EFFECT_POSTURE"),
            "the inert source must refuse {name}"
        );
        let _ = branches
            .review(worth_query_host::ReviewTarget::Merge(MAIN))
            .unwrap();
        branches.switch(MAIN).unwrap();
    }
}
