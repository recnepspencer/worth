//! Use the same cancellable settlement as preview, inside a durable Home action.
//! The host normally owns this Work, so the test enters through worth-home.
use crate::suite::fixture::{clock, HOME};
use std::sync::{Arc, Mutex};
use worth_authz::{FieldPolicy, RebacPolicy, RelationKind};
use worth_exec::{
    issue_root_work, unbounded_budget, CancellationSource, ExecutionRequestPolicy, ExecutionStop,
};
use worth_home::{Home, HomeConfig};
use worth_id::{SchemaAspectId, TableId};
use worth_query_decl::ScopeKey;
use worth_query_host::{ChargedBytes, MAIN};
use worth_query_open::{RamDisk, RamMedia};
use worth_relational::{
    settle_unsealed, AspectDecl, DerivedDecl, DerivedOutput, EmittedEndpoint, LinkedInput,
    LinkedTarget, Observed, Reach, RelationDecl, Schema, UniqueDecl,
};
use worth_value::{GraphLaw, RawBytes, Value, WorthBinaryValue};

const ROOT: TableId = TableId::new(1);
const ITEM: TableId = TableId::new(2);
const MADE: SchemaAspectId = SchemaAspectId::new(1);
const OWNER: SchemaAspectId = SchemaAspectId::new(2);
const DIGEST: SchemaAspectId = SchemaAspectId::new(3);
const NEXT: SchemaAspectId = SchemaAspectId::new(4);
const READ: SchemaAspectId = SchemaAspectId::new(5);
const VIA: u32 = 1;
const LINK: u32 = 2;
const N: u64 = 1025;
const DENSE: SchemaAspectId = SchemaAspectId::new(6);
const CROSS: u32 = 3;
const SWITCH: TableId = TableId::new(3);
const ENABLED: SchemaAspectId = SchemaAspectId::new(7);
const CONTROL: LinkedInput = LinkedInput {
    relation: 4,
    target: LinkedTarget::Direct,
    field: ENABLED,
};
#[derive(Clone, Copy, Eq, PartialEq)]
enum Cut {
    Collected,
    Bound,
    BeforeSeal,
    Sealed,
}
type Stop = Arc<Mutex<Option<(Cut, CancellationSource)>>>;
fn at(stop: &Stop, cut: Cut) {
    if let Some((point, cancel)) = stop.lock().unwrap().as_ref()
        && *point == cut
    {
        cancel.cancel();
    }
}
fn open(disk: &RamDisk, stop: &Stop) -> Home {
    let first = stop.clone();
    let last = stop.clone();
    let key = |n: u64| RawBytes::try_new(n.to_le_bytes()).unwrap();
    let writer = DerivedDecl::tracked(MADE, move |r, owner| {
        r.with_work(|_, work| Ok(work.charge(7, ChargedBytes::ZERO)?))?;
        let dense = r.get(owner, DENSE)?.as_deref() == Some(&[Value::Bool(true)][..]);
        for n in 0..N {
            r.emit(ITEM, key(n), vec![(OWNER, vec![Value::Entity(owner)])])?;
            r.emit_link(
                LINK,
                EmittedEndpoint::Local(key(n)),
                EmittedEndpoint::Keyed(key((n + 1) % N)),
            )?;
        }
        if r.linked_field(CONTROL, None)? == Some(Value::Bool(true)) && dense {
            for i in 0..100 {
                for j in 0..100 {
                    r.emit_link(
                        CROSS,
                        EmittedEndpoint::Local(key(i)),
                        EmittedEndpoint::Keyed(key(j)),
                    )?;
                }
            }
        }
        at(&first, Cut::Collected);
        Ok(DerivedOutput::Inline(vec![Value::Int(1)]))
    })
    .observes(Observed::Aspect(DENSE), Reach::Settled)
    .linked_input(CONTROL)
    .emits(ITEM)
    .disclosed_emission(ITEM, OWNER)
    .emission_key((ITEM, "item"), u64::FINGERPRINT, Some(DIGEST), true)
    .emits_link(LINK)
    .reference_field(LINK, "next")
    .emits_link(CROSS)
    .reference_field(CROSS, "cross");
    let reader = DerivedDecl::tracked(READ, move |r, item| {
        let fields = r.get(item, NEXT)?.unwrap().to_vec();
        at(&last, Cut::Bound);
        Ok(DerivedOutput::Inline(fields))
    })
    .observes(Observed::Aspect(NEXT), Reach::Settled);
    let one = GraphLaw::Cardinality {
        max_out: Some(1),
        max_in: None,
    };
    let schema = Schema::builder()
        .table(ROOT)
        .table(ITEM)
        .table(SWITCH)
        .aspect(AspectDecl::field(ENABLED, SWITCH, FieldPolicy::Open).public_projection(1))
        .relation(
            RelationDecl::new(CONTROL.relation, ROOT, SWITCH).laws(&[one, GraphLaw::CrossContext]),
        )
        .policy(RebacPolicy::new().inherit_through(RelationKind::new(VIA)))
        .relation(RelationDecl::new(VIA, ITEM, ROOT).laws(&[one, GraphLaw::SamePartition]))
        .relation(
            RelationDecl::new(LINK, ITEM, ITEM)
                .law(one)
                .linked_by(NEXT, false),
        )
        .relation(RelationDecl::new(CROSS, ITEM, ITEM))
        .aspect(AspectDecl::field(DENSE, ROOT, FieldPolicy::Open))
        .disclosed_with(ITEM, ROOT, VIA)
        .aspect(AspectDecl::field(MADE, ROOT, FieldPolicy::Open))
        .aspect(AspectDecl::field(OWNER, ITEM, FieldPolicy::Open))
        .aspect(AspectDecl::field(NEXT, ITEM, FieldPolicy::Open))
        .aspect(AspectDecl::field(READ, ITEM, FieldPolicy::Open))
        .aspect(AspectDecl::field(DIGEST, ITEM, FieldPolicy::Open))
        .unique(UniqueDecl::new(DIGEST, 0))
        .derived(writer)
        .derived(reader)
        .build()
        .unwrap();
    Home::open(
        RamMedia::new(disk),
        schema,
        HomeConfig::new(HOME, clock()).birth_key(crate::suite::fixture::paired_key()),
    )
    .unwrap()
    .0
}

#[test]
fn reference_stop_discards_private_claims_and_renewed_work_retries() {
    let mut expected = None;
    for cut in [Cut::Sealed, Cut::Collected, Cut::Bound, Cut::BeforeSeal] {
        let disk = RamDisk::new();
        let cancel = CancellationSource::new();
        let stop = Arc::new(Mutex::new(Some((cut, cancel.clone()))));
        let home = open(&disk, &stop);
        let head = home.branch(MAIN).unwrap().head;
        let attempt = |token: &CancellationSource| {
            let work = issue_root_work(
                ExecutionRequestPolicy::Serial,
                unbounded_budget(),
                token.token(),
            );
            home.act(MAIN, |tx| {
                let root = tx.create_owner(ROOT, ScopeKey::DEFAULT)?;
                settle_unsealed(tx, &work)?;
                at(&stop, Cut::BeforeSeal);
                work.checkpoint()?;
                Ok(root)
            })
        };
        if cut == Cut::Sealed {
            // Match the abandoned root reservation in each cancelled
            // action. An empty action no longer consumes a birth.
            let empty = home.act::<()>(MAIN, |tx| {
                tx.create_owner(ROOT, ScopeKey::DEFAULT)?;
                Err(worth_relational::Error::ReleaseUnavailable)
            });
            assert!(matches!(
                empty,
                Err(worth_relational::Error::ReleaseUnavailable)
            ));
        }
        let result = attempt(&cancel);
        let id = if cut == Cut::Sealed {
            let id = result.unwrap().0;
            cancel.cancel();
            id
        } else {
            let Err(error) = result else {
                panic!("stopped action committed")
            };
            assert_eq!(
                error.interruption(),
                Some(worth_relational::Stop::Execution(ExecutionStop::Cancelled))
            );
            assert_eq!(home.branch(MAIN).unwrap().head, head);
            stop.lock().unwrap().take();
            attempt(&CancellationSource::new()).unwrap().0
        };
        let commit = home.branch(MAIN).unwrap().head;
        assert_ne!(commit, head);
        assert_eq!(*expected.get_or_insert((id, commit)), (id, commit));
        drop(home);
        assert_eq!(open(&disk, &stop).branch(MAIN).unwrap().head, commit);
    }
}

#[test]
fn disclosure_twins_ten_thousand_hidden_references_do_not_move_the_commit_budget() {
    use crate::suite::fixture::{budget, EDITED_ELSEWHERE};
    use worth_authz::{Ability, Grant, GrantTarget, Rights};
    use worth_id::EntityId;
    use worth_value::EdgeDirection;

    let actor = EntityId::new(TableId::new(90), 1, 0);
    let auditor = EntityId::new(TableId::new(90), 2, 0);
    let private = EDITED_ELSEWHERE[0];
    let mut baseline = None;
    for dense in [false, true] {
        let home = open(&RamDisk::new(), &Arc::default());
        let ((switch, hidden), _) = home
            .act(MAIN, |tx| {
                for (who, scope) in [(actor, ScopeKey::DEFAULT), (auditor, private)] {
                    tx.set_principal(who, true)?;
                    for (rule, rights, target) in [
                        (
                            91,
                            Rights::of(&[Ability::Enter, Ability::Commit]),
                            GrantTarget::Branch(MAIN),
                        ),
                        (
                            92,
                            Rights::of(&[Ability::Read, Ability::Write]),
                            GrantTarget::Scope(scope),
                        ),
                    ] {
                        tx.grant(&Grant::allow(
                            EntityId::new(TableId::new(rule), who.slot(), 0),
                            who,
                            rights,
                            target,
                        ))?;
                    }
                }
                let switch = tx.create(SWITCH, 0, ScopeKey::DEFAULT)?;
                tx.put(switch, ENABLED, vec![Value::Bool(false)])?;
                let hidden = tx.create_owner(ROOT, private)?;
                tx.put(hidden, DENSE, vec![Value::Bool(dense)])?;
                tx.relate(CONTROL.relation, hidden, switch)?;
                Ok((switch, hidden))
            })
            .unwrap();
        let count = || {
            let reader = home.view(MAIN, auditor, None).unwrap();
            let children = reader
                .adjacent((VIA, EdgeDirection::In), hidden, 2000)
                .unwrap();
            let items: Vec<_> = children.steps().iter().map(|&(_, item)| item).collect();
            assert_eq!(items.len() as u64, N);
            let (pairs, truncated) = reader
                .adjacent_many((CROSS, EdgeDirection::Out), &items, 10001)
                .unwrap();
            assert!(!truncated);
            pairs.len()
        };
        assert!(!home
            .view(MAIN, actor, None)
            .unwrap()
            .exists(hidden)
            .unwrap());
        assert_eq!(count(), 0);

        // Calibrate the ledger on a separate draft. Every budget probe below
        // starts a fresh authenticated transaction without a rehearsal.
        let edit = || {
            let mut tx = home.begin(MAIN, Some(actor.into())).unwrap();
            tx.put(switch, ENABLED, vec![Value::Bool(true)]).unwrap();
            tx
        };
        let work = issue_root_work(
            ExecutionRequestPolicy::Serial,
            unbounded_budget(),
            worth_exec::uncancellable_token(),
        );
        settle_unsealed(&mut edit(), &work).unwrap();
        let exact = work.ledger().work_units();
        assert!(exact > 1);
        assert_eq!(*baseline.get_or_insert(exact), exact);
        let commit = |limit| {
            let mut tx = edit();
            tx.set_budget(budget(limit, u64::MAX));
            home.commit(tx).into_result()
        };
        let head = home.branch(MAIN).unwrap().head;
        let error = commit(exact - 1).unwrap_err();
        assert_eq!(
            error.interruption(),
            Some(worth_relational::Stop::Execution(
                ExecutionStop::BudgetExceeded
            )),
            "{error:?}"
        );
        assert_eq!(home.branch(MAIN).unwrap().head, head);
        commit(exact).unwrap();
        assert_eq!(count(), if dense { 10000 } else { 0 });
        home.act(MAIN, |tx| tx.put(switch, ENABLED, vec![Value::Bool(false)]))
            .unwrap();
        assert_eq!(count(), 0);
        commit(exact + 1).unwrap();
        assert_eq!(count(), if dense { 10000 } else { 0 });
    }
}
