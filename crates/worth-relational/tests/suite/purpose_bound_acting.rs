//! Acting checks on a read view — step-up admission and keyed-receipt
//! replay — ignore purpose-bound `Ability::Custom(_)` allows, while
//! preserving purpose-bound disclosing rights such as `Ability::Reveal`
//! and keeping disclosure probes (`ReadView::permits`) open for field
//! capabilities.

use std::sync::Arc;

use worth_authz::{
    Ability, AbilityId, Audience, AuthChallengePolicy, AuthenticatedEvent, DenialReason,
    FreshAuthDecision, FreshAuthIssuer, FreshAuthRequest, FreshAuthenticator, Grant, GrantTarget,
    IntentDigest, PurposeId, RebacPolicy, Rights,
};
use worth_exec::ExecutionRequestPolicy;
use worth_id::{CommitSeq, EntityId, HomeId, RecoveryEpoch, ScopeKey, Stamp, TableId};
use worth_relational::{
    admit, apply, ActOp, Admission, DbRoot, Error, Fence, Holder, LogPosition, Pages, Prepared,
    ReadView, RowKey, Schema, SnapshotPins, StepUp, SystemCluster, Tx, MAIN, NEVER_RETIRED,
    PRESENCE,
};
use worth_store::{RamDisk, RamMedia, Store, StoreConfig};
use worth_value::Timestamp;

const ORDER: TableId = TableId::new(20);
const SCOPE: ScopeKey = ScopeKey::__from_raw_storage(1);
const ACTOR: EntityId = EntityId::new(TableId::new(90), 1, 0);
const PURPOSE: PurposeId = PurposeId::new(41);
const APPROVE: Ability = Ability::Custom(AbilityId::named("test", "approve"));
const AT: Timestamp = Timestamp::from_unix_micros(1_000_000);

struct Codes;

impl FreshAuthenticator for Codes {
    type Credential = u64;

    fn authenticate(&self, _: FreshAuthRequest<'_>, nonce: &u64) -> Option<AuthenticatedEvent> {
        Some(AuthenticatedEvent::new(*nonce, AT))
    }
}

struct World {
    schema: Schema,
    store: Store,
    admission: Arc<Admission>,
    pins: Arc<SnapshotPins>,
}

impl World {
    fn new() -> Self {
        let schema = Schema::builder()
            .table(ORDER)
            .policy(RebacPolicy::new().with_abilities(Rights::of(&[APPROVE])))
            .build()
            .unwrap();
        let home = HomeId::from_bytes([9; 16]);
        let (store, _) =
            Store::open(RamMedia::new(&RamDisk::new()), StoreConfig::new(home)).unwrap();
        Self {
            schema,
            store,
            admission: Arc::default(),
            pins: Arc::default(),
        }
    }

    fn begin(&self, root: &Arc<DbRoot>, actor: Option<Audience>, nonce: u64) -> Tx {
        let pass = admit::<ActOp>(&self.admission).unwrap();
        let holder = Holder::admit(
            &self.admission,
            worth_relational::Role::Session,
            Fence::SessionThenPublication,
        )
        .unwrap();
        Tx::new(
            self.schema.clone(),
            root.clone(),
            MAIN,
            actor,
            (
                &pass,
                worth_relational::TxNonce::new(
                    nonce,
                    [0; 32],
                    worth_store::BirthKey::new([19; 32]),
                ),
            ),
            (holder, &self.pins),
        )
        .unwrap()
    }

    fn seeded<T>(&self, populate: impl FnOnce(&mut Tx) -> T) -> (Arc<DbRoot>, T) {
        let pages = Pages::recovering(self.store.checkpoint_reader().unwrap());
        let genesis = Arc::new(DbRoot::genesis(&self.schema, self.store.home(), &pages).unwrap());
        let mut seed = self.begin(&genesis, None, 1);
        seed.set_principal(ACTOR, true).unwrap();
        seed.grant(&Grant::allow(
            EntityId::new(TableId::new(95), 1, 0),
            ACTOR,
            Rights::of(&[Ability::Enter, Ability::Commit]),
            GrantTarget::Branch(MAIN),
        ))
        .unwrap();
        seed.grant(&Grant::allow(
            EntityId::new(TableId::new(95), 2, 0),
            ACTOR,
            Rights::of(&[Ability::Read]),
            GrantTarget::Scope(SCOPE),
        ))
        .unwrap();
        seed.grant(
            &Grant::allow(
                EntityId::new(TableId::new(95), 3, 0),
                ACTOR,
                Rights::of(&[APPROVE, Ability::Reveal]),
                GrantTarget::Scope(SCOPE),
            )
            .for_purpose(PURPOSE),
        )
        .unwrap();
        let out = populate(&mut seed);
        let prepared = Prepared::seal_tx(
            seed,
            None,
            None,
            ExecutionRequestPolicy::Serial,
            self.store.blobs(),
            &|| Ok(AT),
        )
        .unwrap();
        let (delta, snapshot) = prepared.admit_on_root(&genesis, None).unwrap().unwrap();
        let at = LogPosition {
            lsn: 1,
            stamp: Stamp::new(RecoveryEpoch::new(1), CommitSeq::new(1)),
        };
        let head = apply(&genesis, &self.schema, &delta, at, snapshot).unwrap();
        (Arc::new(head), out)
    }
}

#[test]
fn purpose_bound_custom_ability_refuses_step_up_while_reveal_still_passes() {
    let world = World::new();
    let (head, entity) = world.seeded(|tx| tx.create(ORDER, 0, SCOPE).unwrap());
    let audience = Audience::new(ACTOR, MAIN, AT).with_purpose(Some(PURPOSE));
    let view = ReadView::at(world.schema.clone(), head, audience, None).unwrap();

    // Disclosure probe still honors purpose-bound field capability.
    assert!(view.permits(APPROVE, GrantTarget::Entity(entity)).unwrap());

    let issuer = FreshAuthIssuer::new(Codes);
    let policy = AuthChallengePolicy::new(60_000_000)
        .trusting(&issuer)
        .single_use();

    let custom_intent = IntentDigest::new([11; 32]);
    let custom_proof = issuer
        .issue(&1, ACTOR, custom_intent, [GrantTarget::Entity(entity)])
        .unwrap();
    let custom_step = StepUp {
        policy: &policy,
        intent: custom_intent,
        needed: Rights::of(&[APPROVE]),
    };
    assert_eq!(
        view.step_up(entity, custom_step, Some(&custom_proof))
            .unwrap(),
        FreshAuthDecision::Denied(DenialReason::NotGranted)
    );

    let reveal_intent = IntentDigest::new([22; 32]);
    let reveal_proof = issuer
        .issue(&2, ACTOR, reveal_intent, [GrantTarget::Entity(entity)])
        .unwrap();
    let reveal_step = StepUp {
        policy: &policy,
        intent: reveal_intent,
        needed: Rights::of(&[Ability::Reveal]),
    };
    assert!(matches!(
        view.step_up(entity, reveal_step, Some(&reveal_proof))
            .unwrap(),
        FreshAuthDecision::Allowed(_)
    ));
}

#[test]
fn purpose_bound_custom_ability_refuses_keyed_receipt_replay() {
    let world = World::new();
    let key = RowKey::system(
        SystemCluster::KeyedRuns,
        EntityId::new(TableId::new(1), 42, 0),
        PRESENCE,
    );
    let digest = [7; 32];
    let (head, entity) = world.seeded(|tx| {
        let entity = tx.create(ORDER, 0, SCOPE).unwrap();
        tx.record_keyed_receipt(key, ACTOR, NEVER_RETIRED, digest, Vec::new())
            .unwrap();
        entity
    });

    let audience = Audience::new(ACTOR, MAIN, AT).with_purpose(Some(PURPOSE));
    let mut tx = world.begin(&head, Some(audience), 2);
    let refused = tx.decide_key(
        key,
        ACTOR,
        NEVER_RETIRED,
        digest,
        Some((APPROVE, entity)),
        None,
    );
    let err = refused
        .err()
        .expect("purpose-bound custom replay must fail");
    assert!(
        matches!(
            err,
            Error::Authz(worth_authz::Error::MissingRight {
                principal,
                ability,
                target,
            }) if principal == ACTOR && ability == APPROVE && target == GrantTarget::Entity(entity)
        ),
        "expected MissingRight refusal on purpose-bound custom replay, got: {err:?}"
    );
}
