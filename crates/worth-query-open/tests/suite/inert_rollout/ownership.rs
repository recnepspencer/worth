//! Landing an ownership edit may change the reviewer's permission to
//! reveal a vault's existing PIN without changing the PIN itself.
use super::super::fixture::{grant, text, Folder, Vault, HOME};
use super::*;
use worth_query_decl::lowering::Seal;
use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, ScopeKey,
    SecretField, WorthEntity,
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

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "vault.op")]
#[repr(u8)]
pub enum VaultOp {
    SeedOwnerAndLocker {
        relate_owner: bool,
    } = 1,
    SealLockerPin {
        locker: EntityRef<Locker>,
        pin: BoundedString<32>,
    } = 2,
    MoveAndUpdate {
        parent: EntityRef<Vault>,
        folder: EntityRef<Folder>,
        locker: EntityRef<Locker>,
        destination: u64,
        owner_change: u8,
    } = 3,
    SetFolderLabel {
        folder: EntityRef<Folder>,
        label: BoundedString<16>,
    } = 4,
    InsertVault {
        label: BoundedString<32>,
    } = 5,
    SetVaultPin {
        vault: EntityRef<Vault>,
        pin: Option<BoundedString<32>>,
    } = 6,
}

#[derive(Debug, Default)]
pub struct VaultOut {
    pub vaults: Vec<EntityRef<Vault>>,
    pub lockers: Vec<EntityRef<Locker>>,
    pub folders: Vec<EntityRef<Folder>>,
}

#[worth_query_host::action(name = "vault.edit", writes(Vault, Locker, Folder, Owner))]
pub fn edit_vault(
    w: &mut worth_query_host::Draft<'_, Vaults, EditVault>,
    op: VaultOp,
) -> Result<VaultOut, worth_query_host::Error> {
    let mut out = VaultOut::default();
    let keys = LocalKmsProvider::from_master_key([5; 32]);
    let scope = KmsScope::new("vault").unwrap();
    match op {
        VaultOp::SeedOwnerAndLocker { relate_owner } => {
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
            if relate_owner {
                w.relate::<Owner>(parent, folder)?;
            }
            out.folders.push(folder);
            out.vaults.push(parent);
            out.lockers.push(locker);
        }
        VaultOp::SealLockerPin { locker, pin } => {
            w.seal(locker, Locker::PIN, &pin, (&keys, &scope))?;
        }
        VaultOp::MoveAndUpdate {
            parent,
            folder,
            locker,
            destination,
            owner_change,
        } => {
            w.move_scope(parent, ScopeKey::__from_raw_storage(destination))?;
            match owner_change {
                1 => w.relate::<Owner>(parent, folder)?,
                2 => w.unrelate::<Owner>(parent, folder)?,
                _ => {}
            }
            w.set(locker, Locker::LABEL, text("after"))?;
        }
        VaultOp::SetFolderLabel { folder, label } => {
            w.set(folder, Folder::LABEL, label)?;
        }
        VaultOp::InsertVault { label } => {
            out.vaults.push(w.insert(Vault {
                label,
                pin: None,
                drawing: None,
            })?);
        }
        VaultOp::SetVaultPin { vault, pin } => match pin {
            Some(pin) => w.seal(vault, Vault::PIN, &pin, (&keys, &scope))?,
            None => w.set(vault, Vault::PIN, None)?,
        },
    }
    Ok(out)
}

worth_program! {
    pub struct Vaults;
    name: "vaults",



    declare: [Vault, Locker, Folder, EditVault, Owner],
    authorization: BranchAuthorization::all_from(RebacPolicy::new().inherit_through::<Owner>()),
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
    let out = session
        .act(Run::fresh(EditVault {
            op: VaultOp::SeedOwnerAndLocker {
                relate_owner: matches!(change, Change::RemoveOwner),
            },
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let (locker, parent, folder) = (out.lockers[0], out.vaults[0], out.folders[0]);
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
    session
        .act(Run::fresh(EditVault {
            op: VaultOp::SealLockerPin {
                locker,
                pin: text("1234"),
            },
        }))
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
        .act(Run::fresh(EditVault {
            op: VaultOp::MoveAndUpdate {
                parent,
                folder,
                locker,
                destination: destination.get(),
                owner_change: match change {
                    Change::AddOwner => 1,
                    Change::RemoveOwner => 2,
                    Change::Move => 0,
                },
            },
        }))
        .and_then(Acted::executed)
        .unwrap();
    branches.switch(target).unwrap();
    if diverge {
        session
            .act(Run::fresh(EditVault {
                op: VaultOp::SetFolderLabel {
                    folder,
                    label: text("target"),
                },
            }))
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
    let vault = session
        .act(Run::fresh(EditVault {
            op: VaultOp::InsertVault { label: text("row") },
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0
        .vaults[0];
    let branches = session.branches();
    for (name, value) in [
        ("one", Some("1234")),
        ("two", Some("5678")),
        ("clear", None),
    ] {
        let target = branches.create(&format!("before-{name}")).unwrap();
        session
            .act(Run::fresh(EditVault {
                op: VaultOp::SetVaultPin {
                    vault,
                    pin: value.map(text),
                },
            }))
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
