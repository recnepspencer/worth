//! A sealed field opens only for a principal holding reveal, only once its
//! own commit has spent a fresh step-up proof, and never in an isolated
//! copy of the home.

use std::sync::Arc;

use worth_authz::{
    Ability, AuthChallenge, AuthChallengePolicy, AuthenticatedEvent, DisclosedField,
    Error as AuthzError, FreshAuthAdmission, FreshAuthIssuer, FreshAuthRefusal, FreshAuthRequest,
    FreshAuthenticator, GrantTarget, IntentDigest,
};
use worth_home::{Home, HomeConfig, LaterAuthority, Restored};
use worth_id::{EntityId, HomeId, Stamp};
use worth_relational::{DriverOutcome, EffectPosture, Error, ReadView, RevealRequest, MAIN};
use worth_store::{
    BackupArchive, BackupRequest, DirectoryMode, RamDisk, RamMedia, RecoveryLimits, StoreSource,
};
use worth_value::{
    seal_secret, KmsScope, LocalKmsProvider, SecretBinding, SecretInput, Timestamp, Value,
};

use crate::suite::effect_ledger;
use crate::suite::fixture::{self, admit, home, labelled, principal, PRIVATE, SCOPE};

const INTENT: IntentDigest = IntentDigest::new([1; 32]);

pub(in crate::suite) type Proven = (FreshAuthAdmission, IntentDigest);

struct Device;

impl FreshAuthenticator for Device {
    type Credential = u64;
    fn authenticate(&self, _: FreshAuthRequest<'_>, nonce: &u64) -> Option<AuthenticatedEvent> {
        Some(AuthenticatedEvent::new(
            *nonce,
            Timestamp::from_unix_micros(0),
        ))
    }
}

/// `who`'s admitted step-up for `INTENT`, under a policy that makes each
/// proof single-use when `single` says so.
pub(in crate::suite) fn proven(home: &Home, who: EntityId, (nonce, single): (u64, bool)) -> Proven {
    let device = FreshAuthIssuer::new(Device);
    let reusable = AuthChallengePolicy::new(u64::MAX).trusting(&device);
    let policy = if single {
        reusable.single_use()
    } else {
        reusable
    };
    let target = GrantTarget::Scope(SCOPE);
    let proof = device.issue(&nonce, who, INTENT, [target]).unwrap();
    let challenge = AuthChallenge::new(who, INTENT, target);
    let now = home.clock().unwrap();
    let admission = policy.admit(&proof, &challenge, now, |_| false);
    (admission.unwrap(), INTENT)
}

/// Spends `proven` for `who`, answering the stamp it was spent at.
pub(in crate::suite) fn spend(
    home: &Home,
    who: EntityId,
    (admission, intent): Proven,
) -> Result<Stamp, Error> {
    let mut tx = home.begin(MAIN, None)?;
    tx.spend_fresh_auth(who, intent, admission)?;
    Ok(home.commit(tx).into_result()?.stamp())
}

fn reveal(
    view: &ReadView,
    request: RevealRequest<'_>,
    (proven, spent): (Proven, Stamp),
    provider: &LocalKmsProvider,
) -> Result<String, Error> {
    let authorized = view.authorize_reveal(request, proven, spent)?;
    let opened = ReadView::reveal_field::<String>(authorized, provider)?;
    Ok(opened.expose().clone())
}

fn refused(outcome: Result<String, Error>, why: FreshAuthRefusal) {
    assert!(
        matches!(&outcome, Err(Error::Authz(AuthzError::FreshAuthRefused { refusal })) if *refusal == why),
        "{outcome:?}"
    );
}

/// A home holding "hunter2" sealed in one row, which `principal(3)` may
/// reveal.
fn sealed(provider: &LocalKmsProvider, kms: &KmsScope) -> (Home, EntityId) {
    let home = home();
    let node = labelled(&home, "keeper", 1);
    let binding = SecretBinding {
        home: HomeId::from_bytes([9; 16]),
        entity: node,
        aspect: "private",
        field: "secret",
        scope: kms,
    };
    let plaintext = SecretInput::new(&"hunter2".to_string()).unwrap();
    let envelope = seal_secret(provider, binding, &plaintext).unwrap();
    home.act(MAIN, |tx| {
        tx.put(
            node,
            PRIVATE,
            vec![Value::Int(1), Value::Int(2), Value::secret(envelope)],
        )
    })
    .unwrap();
    let reveals = [Ability::Read, Ability::ReadSensitive, Ability::Reveal];
    admit(&home, principal(3), SCOPE, &reveals);
    (home, node)
}

fn request(kms: &KmsScope, entity: EntityId) -> RevealRequest<'_> {
    RevealRequest {
        entity,
        aspect: PRIVATE,
        field: 2,
        aspect_name: "private",
        field_name: "secret",
        kms,
    }
}

#[test]
fn a_secret_opens_only_with_the_reveal_ability() {
    let provider = LocalKmsProvider::from_master_key([5; 32]);
    let kms = KmsScope::new("suite").unwrap();
    let (home, node) = sealed(&provider, &kms);
    let (plain, revealer) = (principal(2), principal(3));
    admit(&home, plain, SCOPE, &[Ability::Read]);
    let view = home.view(MAIN, plain, None).unwrap();
    let row = view.get(node, PRIVATE).unwrap().unwrap();
    assert_eq!(row.field(1), Some(&DisclosedField::Withheld));
    assert!(matches!(row.field(2), Some(DisclosedField::Redacted(_))));
    let answer = |who, nonce| {
        let proven = proven(&home, who, (nonce, true));
        let spent = spend(&home, who, proven).unwrap();
        let view = home.view(MAIN, who, None).unwrap();
        reveal(&view, request(&kms, node), (proven, spent), &provider)
    };
    assert!(matches!(
        answer(plain, 1),
        Err(Error::Authz(AuthzError::MissingRight { .. }))
    ));
    assert_eq!(answer(revealer, 2).unwrap(), "hunter2");
}

#[test]
fn a_secret_stays_sealed_until_the_revealers_own_commit_spends_the_proof() {
    let provider = LocalKmsProvider::from_master_key([5; 32]);
    let kms = KmsScope::new("suite").unwrap();
    let (home, node) = sealed(&provider, &kms);
    let revealer = principal(3);
    let open = |proven, spent| {
        let view = home.view(MAIN, revealer, None).unwrap();
        reveal(&view, request(&kms, node), (proven, spent), &provider)
    };
    let single = proven(&home, revealer, (7, true));
    let unspent = home.act(MAIN, |_| Ok(())).unwrap().1.stamp();
    refused(open(single, unspent), FreshAuthRefusal::NotSpent);
    let before = home.view(MAIN, revealer, None).unwrap();
    let spent = spend(&home, revealer, single).unwrap();
    // A view taken before the spend cannot vouch for it, and neither can a
    // caller that lost the race to spend the same proof.
    let early = reveal(&before, request(&kms, node), (single, spent), &provider);
    refused(early, FreshAuthRefusal::NotSpent);
    let lost = spend(&home, revealer, single);
    assert!(matches!(
        lost,
        Err(Error::Authz(AuthzError::FreshAuthRefused {
            refusal: FreshAuthRefusal::AlreadySpent
        }))
    ));
    let later = home.act(MAIN, |_| Ok(())).unwrap().1.stamp();
    refused(open(single, later), FreshAuthRefusal::NotSpent);
    assert_eq!(open(single, spent).unwrap(), "hunter2");
    // A proof its policy lets be used again is never spent.
    let reusable = proven(&home, revealer, (8, false));
    let used = spend(&home, revealer, reusable).unwrap();
    refused(open(reusable, used), FreshAuthRefusal::NotSpent);
    // Nor does one principal's spend open another's read.
    let other = principal(4);
    let theirs = proven(&home, other, (7, true));
    let spent = spend(&home, other, theirs).unwrap();
    refused(open(theirs, spent), FreshAuthRefusal::WrongPrincipal);
}

#[test]
fn an_isolated_restore_sends_no_effect_and_opens_no_secret() {
    let provider = LocalKmsProvider::from_master_key([5; 32]);
    let kms = KmsScope::new("suite").unwrap();
    let (home, node) = sealed(&provider, &kms);
    let revealer = principal(3);
    // Spent before the backup, so the copy holds the spend as well.
    let proven = proven(&home, revealer, (9, true));
    let spent = spend(&home, revealer, proven).unwrap();
    let id = effect_ledger::enqueue(&home, 17);
    let original = home.effect(id).unwrap();
    let mut archive = BackupArchive::on_media(
        Arc::new(RamMedia::new(&RamDisk::new())),
        DirectoryMode::CreateOnly,
    )
    .unwrap();
    let limits = RecoveryLimits::default();
    let backup = BackupRequest {
        attempt: [1; 32],
        deployment: [2; 32],
        limits,
    };
    let base = home.backup(&mut archive, backup, [3; 32]).unwrap();
    let chain = archive.verify_base(base.id, limits).unwrap();
    let disk = RamDisk::new();
    let config = || HomeConfig::new(HomeId::from_bytes([53; 16]), fixture::clock());
    let media = || StoreSource::Shared(Arc::new(RamMedia::new(&disk)));
    let identity = (base.cut.home, [2; 32], [3; 32]);
    let restored = Home::restore(
        media(),
        fixture::schema(),
        config(),
        identity,
        (&chain, chain.point(base.cut.through).unwrap(), limits),
        LaterAuthority::Refuse,
    );
    let Ok(Restored::Child(first, _)) = restored else {
        panic!("a checkpoint restores");
    };
    let driver = effect_ledger::provider(DriverOutcome::Completed);
    let check = |child: Home| {
        assert!(!child.branch(MAIN).unwrap().is_live());
        assert_eq!(child.effect(id).unwrap(), original);
        assert_eq!(child.effect_posture().unwrap(), EffectPosture::Inert);
        assert!(matches!(
            child.set_effect_posture(EffectPosture::Live),
            Err(Error::EffectPosture { branch: MAIN })
        ));
        assert!(matches!(
            child.drive_effects(&driver, 1),
            Err(Error::EffectPosture { branch: MAIN })
        ));
        let view = child.view(MAIN, revealer, None).unwrap();
        assert!(matches!(
            reveal(&view, request(&kms, node), (proven, spent), &provider),
            Err(Error::EffectPosture { branch: MAIN })
        ));
    };
    check(*first);
    disk.crash();
    check(Home::open_isolated(media(), fixture::schema(), config(), identity).unwrap());
    assert!(driver.sent.lock().unwrap().is_empty());
}
