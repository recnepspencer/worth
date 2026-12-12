//! Landing an ownership edit may change the reviewer's permission to
//! reveal a vault's existing PIN without changing the PIN itself.
use super::super::fixture::{grant, text, Folder, Vault, HOME};
use super::*;
use worth_query_decl::{
    worth_program, BranchAuthorization, RebacPolicy, WorthAction, WorthRelation, WorthSchema,
};
use worth_query_host::{
    CursorKey, Home, HomeConfig, KmsScope, LandingOutcome, LandingRequest, LocalKmsProvider, Seal,
};

#[derive(WorthSchema)]
#[worth(relation = "vault.owner", from = Vault, to = Folder)]
pub struct Owner;

#[derive(WorthAction)]
#[worth(action = "vault.edit", writes(Vault, Folder, Owner))]
pub struct EditVault {}

worth_program! {
    pub struct Vaults;
    name: "vaults",
    entities: [Vault, Folder],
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

fn land(gain: bool, diverge: bool, production: bool) {
    let home = home();
    let who = principal(&home, "editor", OWNER);
    let session = home.session(who).unwrap();
    let ((vault, folder), _) = session
        .act::<EditVault, _>(Run::Fresh, who, None, |w| {
            let folder = w.insert(Folder {
                label: text("owner"),
            })?;
            let vault = w.insert(Vault {
                label: text("before"),
                pin: None,
                drawing: None,
            })?;
            if !gain {
                w.relate::<Owner>(vault, folder)?;
            }
            Ok((vault, folder))
        })
        .and_then(Acted::executed)
        .unwrap();
    grant(
        &home,
        ("reveal", who),
        &[Ability::Reveal],
        GrantTarget::Entity(folder.id()),
    );
    let keys = LocalKmsProvider::from_master_key([5; 32]);
    let scope = KmsScope::new("vault").unwrap();
    session
        .act::<EditVault, _>(Run::Fresh, vault.id(), None, |w| {
            w.seal(vault, Vault::PIN, &text("1234"), (&keys, &scope))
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
        .act::<EditVault, _>(Run::Fresh, vault.id(), None, |w| {
            if gain {
                w.relate::<Owner>(vault, folder)?;
            } else {
                w.unrelate::<Owner>(vault, folder)?;
            }
            w.set(vault, Vault::LABEL, text("after"))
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
            session.pin().unwrap().view(vault).unwrap().pin.seal(),
            Seal::Revealable(_)
        )
    };
    assert_eq!(revealable(), !gain);
    let request = LandingRequest {
        source,
        resolutions: Default::default(),
    };
    let review = branches
        .preview_merge(source, &request.resolutions)
        .unwrap();
    assert_eq!(review.fast_forward(), !diverge);
    assert_eq!(
        branches
            .readiness_for(source, &request.resolutions, who)
            .unwrap(),
        *review.readiness()
    );
    let outcome = branches.try_land(&request).unwrap();
    assert!(matches!(outcome, LandingOutcome::Landed { .. }));
    assert_eq!(revealable(), gain);
}

#[test]
fn reviews_and_landing_follow_inherited_reveal_across_ownership_edits() {
    for gain in [false, true] {
        for diverge in [false, true] {
            for production in [false, true] {
                land(gain, diverge, production);
            }
        }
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
        let plan = Default::default();
        let preview = branches.preview_merge(source, &plan);
        assert!(
            matches!(preview, Err(worth_query_host::Error::Relational(ref error))
            if matches!(**error, worth_relational::Error::EffectPosture { .. })),
            "the inert source must refuse {name}"
        );
        branches.preview_merge(MAIN, &plan).unwrap();
        branches.switch(MAIN).unwrap();
    }
}
