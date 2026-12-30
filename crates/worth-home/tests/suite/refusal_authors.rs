//! Who a failed commit names. A reader of a refused output fails as that
//! output did, under its author, whatever the reader then says itself. An
//! actor that may not see the author is told only that nothing is released.
//! The first stop ends the commit before any refusal is judged. Failed
//! storage is a fact of the rows an output read, so it too is told only to an
//! actor that sees the output.

use std::num::NonZeroU64;
use std::sync::{Arc, Mutex};

use worth_authz::{Ability, FieldPolicy, RebacPolicy};
use worth_exec::{ChargedBytes, ExecutionBudget, ExecutionStop};
use worth_home::Home;
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, DerivedReads, Error, ProducerLabel, Refusal, Schema,
    Stop, Unproduced, MAIN,
};
use worth_store::{Media, RamDisk, RamMedia};
use worth_value::Value;

use super::classes::Class;
use super::fixture::{admit, clock, open, principal, refused, text, SCOPE};
use super::formal_vectors::lean_vector;

const LEAN: &str =
    include_str!("../../../../proofs/lean/composition/stopped_attempt/StoppedAttempt.lean");

const CASTINGS: Class = Class {
    child: TableId::new(31),
    owner: TableId::new(32),
    via: 31,
};
const NOTE: SchemaAspectId = SchemaAspectId::new(31);
const PRICE: SchemaAspectId = SchemaAspectId::new(32);
const QUOTE: SchemaAspectId = SchemaAspectId::new(33);
const MARGIN: SchemaAspectId = SchemaAspectId::new(34);
/// Reads `QUOTE` and `MARGIN`, and so is as sensitive as they are.
const LABEL: SchemaAspectId = SchemaAspectId::new(35);
/// The producers as the model numbers them.
const PRODUCERS: [(&str, u32); 3] = [("mill.quote", 11), ("mill.label", 22), ("mill.margin", 33)];
/// The note of the casting that no commit but a faulty one reads.
const FAR: &str = "the note on the far casting";
const CASTING_COUNT: usize = 600;

/// How the label goes about its casting.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Label {
    /// Passes on whatever stops it.
    Reads,
    /// Catches what stopped it and refuses for a reason of its own.
    Swallows,
    /// Refuses without reading an output.
    Refuses,
    /// Meets these stops in order, hides both and answers.
    Meets(&'static [Stop]),
}

const OVERRUN: Stop = Stop::Execution(ExecutionStop::BudgetExceeded);

#[derive(Clone, Copy, Debug)]
struct Script {
    label: Label,
    /// The producer that refuses, and what it knows of the hidden price.
    refuses: Option<(SchemaAspectId, i64)>,
    far: Option<EntityId>,
}

type Told = Arc<Mutex<Script>>;

fn price(
    reads: &mut DerivedReads<'_, '_>,
    casting: EntityId,
    (output, told): (SchemaAspectId, &Told),
) -> Result<DerivedOutput, Unproduced> {
    let price = reads.get(casting, PRICE)?;
    if let Some((refusing, evidence)) = told.lock().unwrap().refuses
        && refusing == output
    {
        return Err(Unproduced::Refused(Refusal::encode(&evidence)?));
    }
    Ok(price.map_or(DerivedOutput::Absent, |price| {
        DerivedOutput::Inline(price.to_vec())
    }))
}

fn label(
    reads: &mut DerivedReads<'_, '_>,
    casting: EntityId,
    told: &Told,
) -> Result<DerivedOutput, Unproduced> {
    let Script { label, far, .. } = *told.lock().unwrap();
    let own = || Err(refused("the label's own"));
    reads.get(casting, PRICE)?;
    match label {
        Label::Refuses => return own(),
        Label::Meets(stops) => {
            for stop in stops {
                let met = match stop {
                    Stop::Storage => reads.get(far.unwrap(), NOTE).map(drop),
                    Stop::Execution(_) => {
                        reads.with_work(|_, work| Ok(work.charge(1 << 40, ChargedBytes::ZERO)?))
                    }
                };
                assert!(met.is_err(), "{stop:?}");
            }
        }
        Label::Reads | Label::Swallows => {
            for output in [QUOTE, MARGIN] {
                let read = reads.produced(casting, output);
                if label == Label::Swallows && read.is_err() {
                    return own();
                }
                read?;
            }
        }
    }
    Ok(DerivedOutput::Inline(vec![Value::Int(1)]))
}

fn schema(told: &Told) -> Schema {
    let builder = Schema::builder()
        .table(CASTINGS.child)
        .table(CASTINGS.owner)
        .aspect(AspectDecl::field(NOTE, CASTINGS.child, FieldPolicy::Open));
    let sensitive = [PRICE, QUOTE, MARGIN, LABEL];
    let mut builder = sensitive.into_iter().fold(builder, |builder, aspect| {
        builder.aspect(AspectDecl::field(
            aspect,
            CASTINGS.child,
            FieldPolicy::Sensitive,
        ))
    });
    let named = |producer| ProducerLabel {
        producer,
        field: None,
    };
    for (output, producer) in [(QUOTE, "mill.quote"), (MARGIN, "mill.margin")] {
        let told = told.clone();
        let decl = DerivedDecl::tracked(output, move |reads, casting| {
            price(reads, casting, (output, &told))
        });
        builder = builder.derived(decl.labelled(named(producer)));
    }
    let told = told.clone();
    let decl = DerivedDecl::tracked(LABEL, move |reads, casting| label(reads, casting, &told));
    CASTINGS
        .declare(builder.derived(decl.labelled(named("mill.label"))))
        .policy(CASTINGS.inherited(RebacPolicy::new()))
        .build()
        .unwrap()
}

#[derive(Clone, Copy, Debug)]
enum Actor {
    /// Reads and writes the open fields only.
    Plain,
    /// Reads the sensitive ones too.
    Priced,
}

impl Actor {
    fn id(self) -> EntityId {
        match self {
            Self::Plain => principal(1),
            Self::Priced => principal(2),
        }
    }
}

/// A reopened mill whose far note nobody has read, and rots where the disk
/// keeps it: on its page, or in a blob of its own once it is long enough.
struct Mill {
    home: Home,
    told: Told,
    near: EntityId,
}

fn mill(far: &str) -> Mill {
    let told = Arc::new(Mutex::new(Script {
        label: Label::Reads,
        refuses: None,
        far: None,
    }));
    let disk = RamDisk::new();
    let home = open(&disk, schema(&told), &clock());
    let plain = [Ability::Read, Ability::Write];
    admit(&home, Actor::Plain.id(), SCOPE, &plain);
    let priced = [Ability::Read, Ability::Write, Ability::ReadSensitive];
    admit(&home, Actor::Priced.id(), SCOPE, &priced);
    let (rows, _) = home
        .act(MAIN, |tx| {
            let mut rows = (0..CASTING_COUNT)
                .map(|_| CASTINGS.create(tx, 0, SCOPE))
                .collect::<Result<Vec<_>, _>>()?;
            rows.sort();
            for (at, row) in rows.iter().enumerate() {
                let note = match at == CASTING_COUNT / 2 {
                    true => far.to_owned(),
                    false => "-".repeat(500),
                };
                tx.put(*row, NOTE, vec![text(&note)])?;
                tx.put(*row, PRICE, vec![Value::Int(7)])?;
            }
            Ok(rows)
        })
        .unwrap();
    home.checkpoint().unwrap();
    drop(home);
    let home = open(&disk, schema(&told), &clock());
    let media = RamMedia::new(&disk);
    let files = ["pages", "blobs/segments"].map(|dir| {
        let names = media.list(dir).unwrap().into_iter();
        names.map(move |name| format!("{dir}/{name}"))
    });
    let mut rotten = 0;
    for file in files.into_iter().flatten() {
        let bytes = disk.contents(&file).unwrap_or_default();
        for at in occurrences(&bytes, FAR.as_bytes()) {
            assert!(disk.corrupt(&file, at, &[bytes[at] ^ 1]));
            rotten += 1;
        }
    }
    assert!(rotten > 0, "the far note is on the disk");
    told.lock().unwrap().far = Some(rows[CASTING_COUNT / 2]);
    Mill {
        home,
        told,
        near: rows[0],
    }
}

fn occurrences(within: &[u8], bytes: &[u8]) -> Vec<usize> {
    let windows = within.windows(bytes.len()).enumerate();
    windows
        .filter_map(|(at, seen)| (seen == bytes).then_some(at))
        .collect()
}

impl Mill {
    /// What `actor` is told of a commit that writes the near casting as
    /// `label` and `refuses` have it end, with the head where it was.
    fn told(&self, label: Label, refuses: Option<(SchemaAspectId, i64)>, actor: Actor) -> Error {
        {
            let mut told = self.told.lock().unwrap();
            (told.label, told.refuses) = (label, refuses);
        }
        let head = self.home.branch(MAIN).unwrap().head();
        let mut tx = self.home.begin(MAIN, Some(actor.id().into())).unwrap();
        tx.set_budget(ExecutionBudget::bounded(
            NonZeroU64::new(1 << 24).unwrap(),
            NonZeroU64::MAX,
        ));
        // Every producer reads the price, so all three run.
        tx.put(self.near, PRICE, vec![Value::Int(8)]).unwrap();
        let error = self.home.commit(tx).into_result().unwrap_err();
        assert_eq!(self.home.branch(MAIN).unwrap().head(), head, "{error:?}");
        error
    }
}

/// `StoppedAttempt.lean` numbers what a report tells: the refusing author,
/// 0 when nothing is released, 1 a stopped execution, 2 failed storage.
fn numbered(error: &Error) -> u32 {
    match (error, error.interruption()) {
        (_, Some(Stop::Execution(_))) => 1,
        (_, Some(Stop::Storage)) => 2,
        (Error::ReleaseUnavailable, None) => 0,
        (Error::ProducerRefused(refused), None) => {
            let named = PRODUCERS
                .iter()
                .find(|(name, _)| *name == refused.label.producer);
            named.unwrap().1
        }
        (other, None) => panic!("{other:?}"),
    }
}

#[test]
fn a_refused_commit_replays_the_proved_refusal_vector() {
    use Actor::{Plain, Priced};
    const STORAGE: Stop = Stop::Storage;
    let (quote, margin) = (Some((QUOTE, 5)), Some((MARGIN, 9)));
    for far in [FAR.to_owned(), FAR.repeat(1 << 12)] {
        let mill = mill(&far);
        let told = [
            (Label::Reads, quote, Plain),
            (Label::Reads, margin, Plain),
            (Label::Reads, quote, Priced),
            (Label::Refuses, None, Priced),
            (Label::Meets(&[OVERRUN, STORAGE]), quote, Priced),
            (Label::Meets(&[STORAGE, OVERRUN]), quote, Priced),
            (Label::Meets(&[STORAGE]), quote, Priced),
        ]
        .map(|(label, refuses, actor)| numbered(&mill.told(label, refuses, actor)));
        assert_eq!(told.to_vec(), lean_vector::<u32>(LEAN, "refusalVector"));
    }
}

/// An actor that does not see the label is told of its overrun request, but
/// of the blob the label could not read no more than of any hidden refusal.
#[test]
fn a_hidden_storage_fault_is_not_told_apart_from_a_hidden_refusal() {
    let mill = mill(&FAR.repeat(1 << 12));
    let told = |label| mill.told(label, None, Actor::Plain);
    for label in [Label::Refuses, Label::Meets(&[Stop::Storage])] {
        let error = told(label);
        assert!(matches!(error, Error::ReleaseUnavailable), "{error:?}");
    }
    let overrun = told(Label::Meets(&[OVERRUN]));
    assert_eq!(overrun.interruption(), Some(OVERRUN));
}

/// The label that caught what stopped it and refused for itself is still
/// reported under the quote, with the quote's evidence.
#[test]
fn a_reader_that_swallows_a_refusal_does_not_become_its_author() {
    let mill = mill(FAR);
    for label in [Label::Reads, Label::Swallows] {
        let told = mill.told(label, Some((QUOTE, 5)), Actor::Priced);
        let Error::ProducerRefused(refused) = &told else {
            panic!("{told:?}")
        };
        assert_eq!(refused.label.producer, "mill.quote");
        assert_eq!(refused.subject, mill.near);
        assert_eq!(refused.refusal.decode::<i64>().unwrap(), 5);
        let hidden = mill.told(label, Some((QUOTE, 5)), Actor::Plain);
        assert_eq!(hidden, Error::ReleaseUnavailable);
    }
}
