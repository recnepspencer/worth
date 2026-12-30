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
use worth_query_host::{RamDisk, RamMedia, ScopeKey, MAIN};
use worth_relational::{
    settle_unsealed, AspectDecl, DerivedDecl, DerivedOutput, EmittedEndpoint, RelationDecl, Schema,
    UniqueDecl,
};
use worth_value::{GraphLaw, InlineBytes, Value, WorthBinaryValue};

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
    let key = |n: u64| InlineBytes::try_new(n.to_le_bytes()).unwrap();
    let writer = DerivedDecl::tracked(MADE, move |r, owner| {
        r.charge(7)?;
        let dense = r.get(owner, DENSE)?.as_deref() == Some(&[Value::Bool(true)][..]);
        for n in 0..N {
            r.emit(ITEM, key(n), vec![(OWNER, vec![Value::Entity(owner)])])?;
            r.emit_link(
                LINK,
                EmittedEndpoint::Local(key(n)),
                EmittedEndpoint::Keyed(key((n + 1) % N)),
            )?;
        }
        if dense {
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
    });
    let one = GraphLaw::Cardinality {
        max_out: Some(1),
        max_in: None,
    };
    let schema = Schema::builder()
        .table(ROOT)
        .table(ITEM)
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
    Home::open(RamMedia::new(disk), schema, HomeConfig::new(HOME, clock()))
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
            // Home assigns a nonce when a transaction begins. Give the
            // control the same nonce by abandoning an empty first action.
            let empty = home.act::<()>(MAIN, |_| Err(worth_relational::Error::ReleaseUnavailable));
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
            assert_eq!(error.stop(), Some(ExecutionStop::Cancelled));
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
fn disclosure_twins_ten_thousand_hidden_references_do_not_move_the_review_budget() {
    use crate::suite::fixture::{budget, EDITED_ELSEWHERE};
    use worth_relational::Error;
    let mut baseline = None;
    for dense in [false, true] {
        let home = open(&RamDisk::new(), &Arc::default());
        let (hidden, _) = home
            .act(MAIN, |tx| {
                let id = tx.create_owner(ROOT, EDITED_ELSEWHERE[0])?;
                tx.put(id, DENSE, vec![Value::Bool(dense)])?;
                Ok(id)
            })
            .unwrap();
        let head = home.branch(MAIN).unwrap().head;
        let preview = |limit| {
            let w = issue_root_work(
                ExecutionRequestPolicy::Serial,
                budget(limit, u64::MAX),
                worth_exec::uncancellable_token(),
            );
            let mut closed = false;
            let res = home.act::<()>(MAIN, |tx| {
                tx.create_owner(ROOT, ScopeKey::DEFAULT)?;
                tx.put(hidden, DENSE, vec![Value::Bool(!dense)])?;
                tx.set_previewer(Some(Arc::new(move |id, _| Ok(id != hidden))));
                settle_unsealed(tx, &w)?;
                closed = true;
                // A private review is discarded, never committed.
                Err(Error::ReleaseUnavailable)
            });
            let error = res.unwrap_err();
            if closed {
                assert!(matches!(error, Error::ReleaseUnavailable));
            } else {
                assert_eq!(
                    error.stop(),
                    Some(ExecutionStop::BudgetExceeded),
                    "{error:?}"
                );
            }
            assert_eq!(home.branch(MAIN).unwrap().head, head);
            (closed, w.ledger().work_units())
        };
        let (ok, exact) = preview(u64::MAX);
        assert!(ok && exact > 1);
        let readings = [preview(exact - 1), preview(exact), preview(exact + 1)];
        assert_eq!(readings.map(|r| r.0), [false, true, true]);
        assert_eq!(*baseline.get_or_insert(readings), readings);
    }
}
