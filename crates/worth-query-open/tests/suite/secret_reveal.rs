//! Secret fields are sealed as their declared plaintext type under key
//! custody, revealed only with a fresh single-use proof from the trusted
//! issuer — spent before anything is decrypted — and rotated to a new key
//! version. Whether a secret is set is itself withheld from a reader who
//! may not reveal it.

use worth_query_decl::lowering::Seal;
use worth_query_decl::{Ability, EntityRef};
use worth_query_host::{
    reveal_intent, Acted, FreshAuthProof, GrantTarget, Home, KeyVersion, KmsScope, Run, Session,
    SnapshotRead,
};
use worth_query_open::LocalKmsProvider;
use worth_query_ops::PinnedSnapshotOpsExt;

use super::fixture::{
    editor_home, guarded_home as step_up_home, issuer, principal, text, Cad, Edit, Vault, EDITOR,
    VIEWER,
};

fn guarded_home() -> (Home<Cad>, Session<Cad>) {
    let home = step_up_home();
    let owner_abilities = [EDITOR, &[Ability::Reveal]].concat();
    let owner = home
        .session(principal(&home, "owner", &owner_abilities))
        .unwrap();
    (home, owner)
}

fn vault(session: &Session<Cad>) -> EntityRef<Vault> {
    let (vault, _) = session
        .act(Run::fresh(session.principal(), Edit {}), |w, _| {
            w.insert(Vault {
                label: text("v"),
                pin: None,
                drawing: None,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    vault
}

fn proof(nonce: u64, session: &Session<Cad>, vault: EntityRef<Vault>) -> FreshAuthProof {
    let intent = reveal_intent(vault, Vault::PIN);
    let target = [GrantTarget::Entity(vault.id())];
    issuer()
        .issue(&nonce, session.principal(), intent, target)
        .unwrap()
}

fn kms() -> KmsScope {
    KmsScope::new("cad.vault").unwrap()
}

#[test]
fn secret_reveal_needs_a_fresh_single_use_proof_and_survives_rotation() {
    let (home, owner) = guarded_home();
    let keys = LocalKmsProvider::from_master_key([9; 32]);
    let vault = vault(&owner);
    let secrets = &owner;
    owner
        .act(Run::fresh(vault, Edit {}), |w, _| {
            w.seal(vault, Vault::PIN, &text("1234"), (&keys, &kms()))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert!(matches!(
        owner.pin().unwrap().view(vault).unwrap().pin.seal(),
        Seal::Revealable(_)
    ));
    let first = proof(1, &owner, vault);
    let revealed = secrets
        .reveal(vault, Vault::PIN, &first, &keys, &kms())
        .unwrap();
    assert_eq!(revealed.expose().as_str(), "1234");
    let spent = (secrets.reveal(vault, Vault::PIN, &first, &keys, &kms())).map(|_| ());
    assert!(
        matches!(spent, Err(ref e) if e.category() == worth_query_host::ErrorKind::StepUpRequired),
        "a single-use proof is spent: {spent:?}"
    );
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let foreign = proof(2, &owner, vault);
    assert!(viewer
        .reveal(vault, Vault::PIN, &foreign, &keys, &kms())
        .is_err());

    keys.activate_version(KeyVersion::new(2), [8; 32]).unwrap();
    assert!(
        owner
            .act(Run::fresh(vault, Edit {}), |w, _| w.rotate(
                vault,
                Vault::PIN,
                (&keys, &kms()),
                KeyVersion::new(2)
            ))
            .and_then(Acted::executed)
            .unwrap()
            .0
    );
    let fresh = proof(3, &owner, vault);
    let rotated = secrets
        .reveal(vault, Vault::PIN, &fresh, &keys, &kms())
        .unwrap();
    assert_eq!(rotated.expose().as_str(), "1234");
}

#[test]
fn a_proof_is_spent_before_decryption_so_a_failed_reveal_still_consumes_it() {
    let (_home, owner) = guarded_home();
    let keys = LocalKmsProvider::from_master_key([9; 32]);
    let vault = vault(&owner);
    let secrets = &owner;
    owner
        .act(Run::fresh(vault, Edit {}), |w, _| {
            w.seal(vault, Vault::PIN, &text("1234"), (&keys, &kms()))
        })
        .and_then(Acted::executed)
        .unwrap();
    let once = proof(11, &owner, vault);
    let wrong_keys = LocalKmsProvider::from_master_key([1; 32]);
    assert!(secrets
        .reveal(vault, Vault::PIN, &once, &wrong_keys, &kms())
        .is_err());
    let replayed = (secrets.reveal(vault, Vault::PIN, &once, &keys, &kms())).map(|_| ());
    assert!(
        matches!(replayed, Err(ref e) if e.category() == worth_query_host::ErrorKind::StepUpRequired),
        "the proof was spent before the failed decryption: {replayed:?}"
    );
}

#[test]
fn a_reader_who_may_not_reveal_cannot_tell_a_sealed_secret_from_none() {
    let (home, owner) = guarded_home();
    let keys = LocalKmsProvider::from_master_key([9; 32]);
    let (sealed, empty) = (vault(&owner), vault(&owner));
    owner
        .act(Run::fresh(sealed, Edit {}), |w, _| {
            w.seal(sealed, Vault::PIN, &text("1234"), (&keys, &kms()))
        })
        .and_then(Acted::executed)
        .unwrap();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let (sealed, empty) = (
        viewer.pin().unwrap().view(sealed).unwrap(),
        viewer.pin().unwrap().view(empty).unwrap(),
    );
    assert_eq!(sealed.pin, empty.pin);
    assert_eq!(sealed.pin.seal(), &Seal::Withheld);
}

#[test]
fn a_home_without_a_step_up_policy_refuses_every_reveal() {
    let (_home, owner) = editor_home();
    let keys = LocalKmsProvider::from_master_key([9; 32]);
    let vault = vault(&owner);
    owner
        .act(Run::fresh(vault, Edit {}), |w, _| {
            w.seal(vault, Vault::PIN, &text("1234"), (&keys, &kms()))
        })
        .and_then(Acted::executed)
        .unwrap();
    let proof = proof(9, &owner, vault);
    assert!(matches!(
        owner.reveal(vault, Vault::PIN, &proof, &keys, &kms()),
        Err(ref e) if e.category() == worth_query_host::ErrorKind::StepUpRequired));
}

#[test]
fn a_sealed_value_does_not_displace_a_visible_clear_from_limited_history() {
    let (_home, owner) = guarded_home();
    let keys = LocalKmsProvider::from_master_key([9; 32]);
    let row = vault(&owner);
    let set = |value| {
        owner
            .act(Run::fresh(row, Edit {}), |w, _| {
                w.seal(row, Vault::PIN, &text(value), (&keys, &kms()))
            })
            .and_then(Acted::executed)
            .unwrap();
    };
    set("1234");
    owner
        .act(Run::fresh(row, Edit {}), |w, _| {
            w.set(row, Vault::PIN, None)
        })
        .and_then(Acted::executed)
        .unwrap();
    let clear = owner.pin().unwrap().commit();
    set("5678");
    let pin = owner.pin().unwrap();
    let history = |limit| {
        pin.why_changed(row, Vault::PIN, limit)
            .unwrap()
            .into_iter()
            .map(|revision| (revision.commit, revision.after.is_none()))
            .collect::<Vec<_>>()
    };
    assert_eq!(history(10), [(clear, true)]);
    assert_eq!(history(1), history(10));
    assert!(history(0).is_empty());
}

#[test]
fn environment_fork_rejects_copied_ciphertext_even_after_authorized_step_up() {
    use super::fixture::{clock, Invoice};
    use worth_query_decl::AuthChallengePolicy;
    use worth_query_host::HomeId;
    use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};
    let (source, owner) = guarded_home();
    let keys = LocalKmsProvider::from_master_key([9; 32]);
    let row = vault(&owner);
    owner
        .act(Run::fresh(row, Edit {}), |w, _| {
            w.seal(row, Vault::PIN, &text("1234"), (&keys, &kms()))
        })
        .and_then(Acted::executed)
        .unwrap();
    let config = HomeConfig::new(
        HomeId::from_bytes([18; 16]),
        clock(),
        CursorKey::new([7; 32]),
    )
    .action_issuer::<Invoice, _>(issuer())
    .fresh_auth(
        AuthChallengePolicy::new(60_000_000)
            .trusting(issuer())
            .single_use(),
    );
    let (child, _) = worth_query_ops::OpsHome::new(&source)
        .environment_fork(RamMedia::new(&RamDisk::new()), config)
        .unwrap();
    let copied = child.session(owner.principal()).unwrap();
    assert_eq!(
        owner.pin().unwrap().view(row).unwrap().pin,
        copied.pin().unwrap().view(row).unwrap().pin
    );
    let authorized = proof(51, &copied, row);
    let reveal = |s: &Session<Cad>| s.reveal(row, Vault::PIN, &authorized, &keys, &kms());
    assert_eq!(reveal(&owner).unwrap().expose().as_str(), "1234");
    assert!(
        matches!(reveal(&copied).map_err(worth_query_runtime::error_into_inner),
        Err(worth_query_runtime::ErrorInner::Relational(e))
        if matches!(*e, worth_relational::Error::Value(worth_value::Error::SecretTampered)))
    );
    assert!(
        matches!(reveal(&copied), Err(ref e) if e.category() == worth_query_host::ErrorKind::StepUpRequired)
    );
}
