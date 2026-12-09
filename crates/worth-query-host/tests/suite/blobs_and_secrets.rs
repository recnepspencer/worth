//! Blob uploads stream, resume, abort and read back; secret fields are
//! sealed under key custody, revealed only with a fresh single-use proof
//! from the trusted issuer, and rotated to a new key version.

use std::io::{Read, Seek, SeekFrom};
use std::sync::OnceLock;

use worth_query_decl::BlobField;
use worth_query_host::{
    reveal_intent, Ability, AuthChallengePolicy, AuthenticatedEvent, DisclosedField, Error,
    FreshAuthIssuer, FreshAuthRequest, FreshAuthenticator, GrantTarget, KeyVersion, KmsScope,
    LocalKmsProvider, RamDisk, RamMedia, ReadAccess, Timestamp,
};

use super::fixture::{config, editor_home, open_on, principal, text, Vault, EDITOR, VIEWER};

#[test]
fn blob_upload_commits_resumes_aborts_and_reads_back_by_seek() {
    let (home, session) = editor_home();
    let blobs = session.blobs();
    let mut upload = blobs.writer().unwrap();
    upload.push(b"outline ").unwrap();
    upload.push(b"of the bracket").unwrap();
    let drawing = upload.commit().unwrap();
    assert_eq!(drawing.length(), 22);
    let (vault, _) = session
        .batch()
        .unwrap()
        .run(|w| {
            w.insert(Vault {
                label: text("v"),
                pin: None,
                drawing: Some(BlobField::new(drawing)),
            })
        })
        .unwrap();
    let stored = *session
        .read(vault)
        .unwrap()
        .value(Vault::DRAWING)
        .unwrap()
        .flatten()
        .unwrap()
        .blob();
    let mut reader = blobs.open(&stored).unwrap();
    reader.seek(SeekFrom::Start(11)).unwrap();
    let mut tail = String::new();
    reader.read_to_string(&mut tail).unwrap();
    assert_eq!(tail, "the bracket");

    let mut staged = blobs.writer().unwrap();
    staged.push(b"half").unwrap();
    let lease = staged.lease();
    drop(staged);
    let whole_text = b"half done";
    let mut resumed = blobs.resume(lease, b"half").unwrap();
    let durable = resumed.len() as usize;
    resumed.push(&whole_text[durable..]).unwrap();
    let whole = resumed.commit().unwrap();
    let mut read = String::new();
    blobs
        .open(&whole)
        .unwrap()
        .read_to_string(&mut read)
        .unwrap();
    assert_eq!(read, "half done");
    let mut direct = blobs.writer().unwrap();
    direct.push(whole_text).unwrap();
    assert_eq!(
        direct.commit().unwrap(),
        whole,
        "a resumed upload names the same content as a direct one"
    );

    let abandoned = blobs.writer().unwrap();
    blobs.abort_staged(abandoned.lease()).unwrap();
    drop(abandoned);
    assert_eq!(home.census().unwrap().blob_staging_leases, 0);
}

/// Codes that authenticate any request, observed at the fixture's instant.
struct Codes;

impl FreshAuthenticator for Codes {
    type Credential = u64;

    fn authenticate(&self, _: FreshAuthRequest<'_>, nonce: &u64) -> Option<AuthenticatedEvent> {
        Some(AuthenticatedEvent::new(
            *nonce,
            Timestamp::from_unix_micros(1_000_000),
        ))
    }
}

fn issuer() -> &'static FreshAuthIssuer<Codes> {
    static ISSUER: OnceLock<FreshAuthIssuer<Codes>> = OnceLock::new();
    ISSUER.get_or_init(|| FreshAuthIssuer::new(Codes))
}

#[test]
fn secret_reveal_needs_a_fresh_single_use_proof_and_survives_rotation() {
    let policy = AuthChallengePolicy::new(60_000_000)
        .trusting(issuer())
        .single_use();
    let home = open_on(RamMedia::new(&RamDisk::new()), config().fresh_auth(policy));
    let owner_abilities = [EDITOR, &[Ability::Reveal]].concat();
    let owner = home
        .session(principal(&home, "owner", &owner_abilities))
        .unwrap();
    let keys = LocalKmsProvider::from_master_key([9; 32]);
    let kms = KmsScope::new("cad.vault").unwrap();
    let (vault, _) = owner
        .batch()
        .unwrap()
        .run(|w| {
            w.insert(Vault {
                label: text("v"),
                pin: None,
                drawing: None,
            })
        })
        .unwrap();
    owner
        .secrets()
        .seal(vault, Vault::PIN, &"1234".to_owned(), &keys, &kms)
        .unwrap();
    assert!(matches!(
        owner.read(vault).unwrap().field(Vault::PIN),
        Some(DisclosedField::Revealable(_))
    ));

    let intent = reveal_intent(vault, Vault::PIN);
    let proof = issuer()
        .issue(
            &1,
            owner.principal(),
            intent,
            [GrantTarget::Entity(vault.id())],
        )
        .unwrap();
    let revealed = owner
        .secrets()
        .reveal(vault, Vault::PIN, &proof, &keys, &kms)
        .unwrap();
    assert_eq!(revealed.expose(), "1234");
    let spent = owner
        .secrets()
        .reveal(vault, Vault::PIN, &proof, &keys, &kms)
        .map(|_| ());
    assert!(
        matches!(spent, Err(Error::StepUpRequired(_))),
        "a single-use proof is spent: {spent:?}"
    );
    let wrong = issuer()
        .issue(
            &2,
            owner.principal(),
            intent,
            [GrantTarget::Entity(vault.id())],
        )
        .unwrap();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    assert!(viewer
        .secrets()
        .reveal(vault, Vault::PIN, &wrong, &keys, &kms)
        .is_err());

    keys.activate_version(KeyVersion::new(2), [8; 32]).unwrap();
    assert!(owner
        .secrets()
        .rotate(vault, Vault::PIN, &keys, &kms, KeyVersion::new(2))
        .unwrap());
    let fresh = issuer()
        .issue(
            &3,
            owner.principal(),
            intent,
            [GrantTarget::Entity(vault.id())],
        )
        .unwrap();
    assert_eq!(
        owner
            .secrets()
            .reveal(vault, Vault::PIN, &fresh, &keys, &kms)
            .unwrap()
            .expose(),
        "1234"
    );
}

#[test]
fn a_home_without_a_step_up_policy_refuses_every_reveal() {
    let (_home, owner) = editor_home();
    let keys = LocalKmsProvider::from_master_key([9; 32]);
    let kms = KmsScope::new("cad.vault").unwrap();
    let (vault, _) = owner
        .batch()
        .unwrap()
        .run(|w| {
            w.insert(Vault {
                label: text("v"),
                pin: None,
                drawing: None,
            })
        })
        .unwrap();
    owner
        .secrets()
        .seal(vault, Vault::PIN, &"1234".to_owned(), &keys, &kms)
        .unwrap();
    let proof = issuer()
        .issue(
            &9,
            owner.principal(),
            reveal_intent(vault, Vault::PIN),
            [GrantTarget::Entity(vault.id())],
        )
        .unwrap();
    assert!(matches!(
        owner
            .secrets()
            .reveal(vault, Vault::PIN, &proof, &keys, &kms),
        Err(Error::StepUpRequired(_))
    ));
}
