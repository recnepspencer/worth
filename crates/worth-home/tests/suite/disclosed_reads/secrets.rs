//! A sealed field opens only for a principal holding reveal, only once its
//! own commit has spent a fresh step-up proof issued for that very field,
//! once per spend, and never in an isolated copy of the home.

use std::sync::Arc;
use std::time::Duration;

use worth_authz::{
    Ability, AuthChallenge, AuthChallengePolicy, AuthenticatedEvent, DisclosedField,
    Error as AuthzError, FreshAuthAdmission, FreshAuthIssuer, FreshAuthRefusal, FreshAuthRequest,
    FreshAuthenticator, GrantTarget, IntentDigest,
};
use worth_home::{Home, HomeConfig, LaterAuthority, Restored};
use worth_id::{EntityId, HomeId};
use worth_relational::{
    ConflictReason, DriverOutcome, EffectPosture, Error, FreshAuthSpend, ReadView, RevealRequest,
    MAIN,
};
use worth_store::{
    BackupArchive, BackupRequest, DirectoryMode, RamDisk, RamMedia, RecoveryLimits, StoreSource,
};
use worth_value::{
    seal_secret, KmsScope, LocalKmsProvider, ManualClock, SecretBinding, SecretInput, Timestamp,
    Value,
};

use crate::suite::effect_ledger;
use crate::suite::fixture::{self, admit, labelled, principal, PRIVATE, SCOPE};

/// Whose proofs never age here, spent one use each.
pub(in crate::suite) const ONCE: AuthChallengePolicy = REUSABLE.single_use();
const REUSABLE: AuthChallengePolicy = AuthChallengePolicy::new(u64::MAX);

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

/// `who`'s admitted step-up for `intent`: an authentication at the epoch,
/// numbered `nonce`, under `policy`.
pub(in crate::suite) fn proven(
    home: &Home,
    (who, intent): (EntityId, IntentDigest),
    (nonce, policy): (u64, AuthChallengePolicy),
) -> FreshAuthAdmission {
    let device = FreshAuthIssuer::new(Device);
    let target = GrantTarget::Scope(SCOPE);
    let proof = device.issue(&nonce, who, intent, [target]).unwrap();
    let challenge = AuthChallenge::new(who, intent, target);
    let now = home.clock().unwrap();
    let policy = policy.trusting(&device);
    policy.admit(&proof, &challenge, now, |_| false).unwrap()
}

/// Spends `admission` for `who` in a commit of its own.
pub(in crate::suite) fn spend(
    home: &Home,
    (who, intent): (EntityId, IntentDigest),
    admission: FreshAuthAdmission,
) -> Result<FreshAuthSpend, Error> {
    let mut tx = home.begin(MAIN, None)?;
    let spend = tx.spend_fresh_auth(who, intent, admission)?;
    home.commit(tx).into_result()?;
    Ok(spend)
}

fn refused<T: std::fmt::Debug>(outcome: Result<T, Error>, why: FreshAuthRefusal) {
    assert!(
        matches!(&outcome, Err(Error::Authz(AuthzError::FreshAuthRefused { refusal })) if *refusal == why),
        "{outcome:?}"
    );
}

/// A home holding "hunter2" sealed in the `secret` field of one row, which
/// `principal(3)` may reveal.
struct Vault {
    home: Home,
    clock: Arc<ManualClock>,
    provider: LocalKmsProvider,
    kms: KmsScope,
    node: EntityId,
    revealer: EntityId,
}

impl Vault {
    fn sealed() -> Self {
        let clock = fixture::clock();
        let home = fixture::open(&RamDisk::new(), fixture::schema(), &clock);
        let provider = LocalKmsProvider::from_master_key([5; 32]);
        let kms = KmsScope::new("suite").unwrap();
        let node = labelled(&home, "keeper", 1);
        let binding = SecretBinding {
            home: HomeId::from_bytes([9; 16]),
            entity: node,
            aspect: "private",
            field: "secret",
            scope: &kms,
        };
        let plaintext = SecretInput::new(&"hunter2".to_string()).unwrap();
        let envelope = seal_secret(&provider, binding, &plaintext).unwrap();
        home.act(MAIN, |tx| {
            tx.put(
                node,
                PRIVATE,
                vec![Value::Int(1), Value::Int(2), Value::secret(envelope)],
            )
        })
        .unwrap();
        let revealer = principal(3);
        let reveals = [Ability::Read, Ability::ReadSensitive, Ability::Reveal];
        admit(&home, revealer, SCOPE, &reveals);
        Self {
            home,
            clock,
            provider,
            kms,
            node,
            revealer,
        }
    }

    /// The reveal a step-up for the sealed field is issued for.
    fn intent(&self) -> IntentDigest {
        IntentDigest::of_reveal(self.node, "private", "secret")
    }

    fn request(&self) -> RevealRequest<'_> {
        RevealRequest {
            entity: self.node,
            aspect: PRIVATE,
            field: 2,
            aspect_name: "private",
            field_name: "secret",
            kms: &self.kms,
        }
    }

    /// The revealer's spend of `nonce` for `intent`.
    fn spent(&self, intent: IntentDigest, nonce: u64) -> FreshAuthSpend {
        let by = (self.revealer, intent);
        spend(&self.home, by, proven(&self.home, by, (nonce, ONCE))).unwrap()
    }

    fn view(&self) -> ReadView {
        self.home.view(MAIN, self.revealer, None).unwrap()
    }

    fn reveal(
        &self,
        view: &ReadView,
        request: RevealRequest<'_>,
        spend: FreshAuthSpend,
    ) -> Result<String, Error> {
        let authorized = view.authorize_reveal(request, spend)?;
        let opened = ReadView::reveal_field::<String>(authorized, &self.provider)?;
        Ok(opened.expose().clone())
    }

    /// Opens the sealed field on a view taken now.
    fn open(&self, spend: FreshAuthSpend) -> Result<String, Error> {
        self.reveal(&self.view(), self.request(), spend)
    }
}

#[test]
fn a_secret_opens_only_with_the_reveal_ability() {
    let vault = Vault::sealed();
    let (home, plain) = (&vault.home, principal(2));
    admit(home, plain, SCOPE, &[Ability::Read]);
    let view = home.view(MAIN, plain, None).unwrap();
    let row = view.get(vault.node, PRIVATE).unwrap().unwrap();
    assert_eq!(row.field(1), Some(&DisclosedField::Withheld));
    assert!(matches!(row.field(2), Some(DisclosedField::Redacted(_))));
    let answer = |who, nonce| {
        let by = (who, vault.intent());
        let spend = spend(home, by, proven(home, by, (nonce, ONCE))).unwrap();
        let view = home.view(MAIN, who, None).unwrap();
        vault.reveal(&view, vault.request(), spend)
    };
    assert!(matches!(
        answer(plain, 1),
        Err(Error::Authz(AuthzError::MissingRight { .. }))
    ));
    assert_eq!(answer(vault.revealer, 2).unwrap(), "hunter2");
}

#[test]
fn a_secret_stays_sealed_until_the_revealers_own_commit_spends_the_proof() {
    let vault = Vault::sealed();
    let (home, by) = (&vault.home, (vault.revealer, vault.intent()));
    // Spent in a transaction that never commits.
    let mut abandoned = home.begin(MAIN, None).unwrap();
    let admission = proven(home, by, (7, ONCE));
    let unlanded = abandoned.spend_fresh_auth(by.0, by.1, admission).unwrap();
    drop(abandoned);
    refused(vault.open(unlanded), FreshAuthRefusal::NotSpent);
    // A view taken before the spend cannot vouch for it.
    let before = vault.view();
    let spent = vault.spent(by.1, 7);
    let early = vault.reveal(&before, vault.request(), spent);
    refused(early, FreshAuthRefusal::NotSpent);
    assert_eq!(vault.open(vault.spent(by.1, 8)).unwrap(), "hunter2");
    // A proof its policy lets be used again is never spent.
    let reusable = spend(home, by, proven(home, by, (9, REUSABLE))).unwrap();
    refused(vault.open(reusable), FreshAuthRefusal::NotSpent);
    // Nor does one principal's spend open another's read.
    let other = (principal(4), by.1);
    let theirs = spend(home, other, proven(home, other, (7, ONCE))).unwrap();
    refused(vault.open(theirs), FreshAuthRefusal::WrongPrincipal);
}

#[test]
fn one_step_up_opens_one_reveal() {
    let vault = Vault::sealed();
    let (home, by) = (&vault.home, (vault.revealer, vault.intent()));
    let admission = proven(home, by, (7, ONCE));
    let [(won, first), (lost, second)] = [(); 2].map(|()| {
        let mut tx = home.begin(MAIN, None).unwrap();
        let spend = tx.spend_fresh_auth(by.0, by.1, admission).unwrap();
        (spend, tx)
    });
    home.commit(first).into_result().unwrap();
    let raced = home.commit(second).into_result();
    assert!(
        matches!(raced, Err(Error::Conflict(ConflictReason::ReadSetChanged))),
        "{raced:?}"
    );
    // The nonce's row is there for both to see; only the one that wrote it
    // has anything to show for it, and showing it takes it.
    refused(vault.open(lost), FreshAuthRefusal::NotSpent);
    assert_eq!(vault.open(won).unwrap(), "hunter2");
    refused(spend(home, by, admission), FreshAuthRefusal::AlreadySpent);
}

#[test]
fn a_step_up_that_expired_after_its_spend_opens_nothing() {
    let vault = Vault::sealed();
    let (home, by) = (&vault.home, (vault.revealer, vault.intent()));
    // Authenticated at the epoch and good through 1.999999s; it is 1s now.
    let brief = AuthChallengePolicy::new(1_999_999).single_use();
    let [last, late] = [1, 2].map(|nonce| {
        let admission = proven(home, by, (nonce, brief));
        spend(home, by, admission).unwrap()
    });
    vault.clock.advance(Duration::from_micros(999_999)).unwrap();
    assert_eq!(vault.open(last).unwrap(), "hunter2");
    vault.clock.advance(Duration::from_micros(1)).unwrap();
    refused(vault.open(late), FreshAuthRefusal::Stale);
}

#[test]
fn a_step_up_opens_only_the_reveal_it_was_issued_for() {
    let vault = Vault::sealed();
    let elsewhere = labelled(&vault.home, "other", 2);
    let others = [
        IntentDigest::of_reveal(elsewhere, "private", "secret"),
        IntentDigest::of_reveal(vault.node, "private", "sensitive"),
        IntentDigest::of_reveal(vault.node, "label", "secret"),
        IntentDigest::of_reveal(vault.node, "privates", "ecret"),
        IntentDigest::new([1; 32]),
    ];
    for (nonce, intent) in (1..).zip(others) {
        refused(
            vault.open(vault.spent(intent, nonce)),
            FreshAuthRefusal::WrongIntent,
        );
    }
    // Nor does this reveal's step-up open any other cell.
    let request = vault.request();
    let asked = [
        RevealRequest {
            entity: elsewhere,
            ..request
        },
        RevealRequest {
            field_name: "sensitive",
            ..request
        },
        RevealRequest {
            aspect_name: "label",
            ..request
        },
    ];
    for (nonce, request) in (10..).zip(asked) {
        let spend = vault.spent(vault.intent(), nonce);
        let outcome = vault.reveal(&vault.view(), request, spend);
        refused(outcome, FreshAuthRefusal::WrongIntent);
    }
    assert_eq!(
        vault.open(vault.spent(vault.intent(), 20)).unwrap(),
        "hunter2"
    );
}

#[test]
fn an_isolated_restore_sends_no_effect_and_opens_no_secret() {
    let vault = Vault::sealed();
    let home = &vault.home;
    // Spent before the backup, so both copies hold the spends as well.
    let spends = [9, 10].map(|nonce| vault.spent(vault.intent(), nonce));
    let id = effect_ledger::enqueue(home, 17);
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
    let check = |child: Home, spend| {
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
        let view = child.view(MAIN, vault.revealer, None).unwrap();
        assert!(matches!(
            vault.reveal(&view, vault.request(), spend),
            Err(Error::EffectPosture { branch: MAIN })
        ));
    };
    let [once, again] = spends;
    check(*first, once);
    disk.crash();
    check(
        Home::open_isolated(media(), fixture::schema(), config(), identity).unwrap(),
        again,
    );
    assert!(driver.sent.lock().unwrap().is_empty());
}
