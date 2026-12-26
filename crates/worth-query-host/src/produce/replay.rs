//! A settled row's callback runs again only if something it read answers
//! differently. The graph keeps what each run read beside what it decided,
//! and replaying those reads in order also rebuilds the graph's edges.
use std::sync::Arc;

use worth_id::{EntityId, SchemaAspectId};
use worth_query_decl::{FieldRef, FieldType, WorthBinaryValue, WorthRow};
use worth_relational::{DerivedReads, IndexQuery, LinkedInput, Unproduced};
use worth_value::{decode_admitted, encode_column, DecodeBudget, InlineBytes, Value};

use super::refusal;
use crate::schema::EntityLayout;

/// What a callback asks for. The engine answers it, or refuses the commit.
#[derive(Clone)]
pub(super) enum Request {
    Field(EntityId, SchemaAspectId),
    Linked(EntityId, LinkedInput),
    Class(EntityId, SchemaAspectId, IndexQuery),
    Denied,
}
pub(super) type Fetch<'a> = dyn FnMut(Request) -> Result<Vec<Value>, Unproduced> + 'a;

#[derive(Eq, PartialEq, WorthBinaryValue)]
#[worth(namespace = "worth.settled.read")]
#[repr(u8)]
enum Read {
    Field(EntityId, u32) = 1,
    Link(EntityId, u32, u32) = 2,
    Members(EntityId, u32, InlineBytes) = 3,
}

impl Read {
    fn of(request: &Request) -> Option<Self> {
        Some(match request {
            Request::Field(id, a) => Self::Field(*id, a.get()),
            Request::Linked(id, l) => Self::Link(*id, l.relation, l.field.get()),
            Request::Class(
                id,
                a,
                IndexQuery::Neighbor {
                    key,
                    end: Some(end),
                    predecessor: false,
                    inclusive: true,
                },
            ) if key == end => Self::Members(*id, a.get(), InlineBytes::try_new(key.clone()).ok()?),
            Request::Class(..) | Request::Denied => return None,
        })
    }
    fn request(&self) -> Request {
        match self {
            Self::Field(id, a) => Request::Field(*id, SchemaAspectId::new(*a)),
            Self::Link(id, relation, a) => Request::Linked(
                *id,
                LinkedInput {
                    relation: *relation,
                    field: SchemaAspectId::new(*a),
                    back: None,
                },
            ),
            Self::Members(id, a, key) => {
                let key = key.as_bytes().to_vec();
                Request::Class(*id, SchemaAspectId::new(*a), equal(key))
            }
        }
    }
}

/// The entries of an ordered index under exactly `key`.
fn equal(key: Vec<u8>) -> IndexQuery {
    IndexQuery::Neighbor {
        end: Some(key.clone()),
        key,
        predecessor: false,
        inclusive: true,
    }
}

pub(super) fn exact(value: &Value) -> Result<IndexQuery, Unproduced> {
    let key = value.ordered_key();
    key.map(equal)
        .ok_or_else(|| Unproduced::refused("invalid ordered membership key"))
}

/// One run: what it was handed beside its reads, those reads and its
/// answer, or the reason it refused.
#[derive(Eq, PartialEq, WorthBinaryValue)]
#[worth(namespace = "worth.settled.decision")]
struct Decision {
    given: InlineBytes,
    observations: Vec<(Read, Vec<Value>)>,
    answer: Option<InlineBytes>,
    refusal: Option<InlineBytes>,
}

pub(super) fn bytes<T: WorthBinaryValue>(value: &T) -> Result<InlineBytes, Unproduced> {
    InlineBytes::try_new(encode_column(value).map_err(refusal)?.into_vec()).map_err(refusal)
}

fn stored<T: WorthBinaryValue>(raw: &InlineBytes) -> Result<T, Unproduced> {
    decode_admitted(raw.as_bytes(), DecodeBudget::STORED).map_err(refusal)
}

/// How one callback came to its answer. A wait is neither.
pub(super) struct Run<T> {
    pub(super) answer: Result<Option<T>, String>,
    pub(super) executed: bool,
    /// It ran again and decided the same.
    pub(super) same: bool,
}

/// Answers from the decision stored under `key` while all it rests on
/// stands, else from `run`.
pub(super) fn decided<T: WorthBinaryValue>(
    reads: &mut DerivedReads<'_, '_>,
    (key, given): (InlineBytes, InlineBytes),
    fetch: impl Fn(&mut DerivedReads<'_, '_>, Request) -> Result<Vec<Value>, Unproduced>,
    run: impl FnOnce(&mut Fetch<'_>) -> Result<Option<T>, Unproduced>,
) -> Result<Run<T>, Unproduced> {
    let prior = reads.decision(&key);
    let prior = prior.map(|raw| Ok::<_, Unproduced>((stored::<Decision>(&raw)?, raw)));
    let prior = prior.transpose()?;
    if let Some((decision, raw)) = &prior
        && decision.given == given
    {
        let mut stands = true;
        for (read, answer) in &decision.observations {
            stands = fetch(reads, read.request())? == *answer;
            if !stands {
                break;
            }
        }
        if stands {
            reads.decide(key, raw.clone())?;
            let answer = match &decision.refusal {
                Some(reason) => Err(stored(reason)?),
                None => Ok(decision.answer.as_ref().map(stored).transpose()?),
            };
            return Ok(Run {
                answer,
                executed: false,
                same: false,
            });
        }
    }
    let mut observations = Vec::new();
    let mut replayable = true;
    let answer = run(&mut |request| {
        let read = Read::of(&request);
        let answer = fetch(reads, request);
        match (read, &answer) {
            (Some(read), Ok(values)) => observations.push((read, values.clone())),
            (None, _) | (_, Err(_)) => replayable = false,
        }
        answer
    });
    let answer = match answer {
        Ok(answer) => Ok(answer),
        Err(error) => Err(error.into_refusal()?),
    };
    let mut same = false;
    if replayable {
        let decision = Decision {
            given,
            observations,
            answer: match &answer {
                Ok(answer) => answer.as_ref().map(bytes).transpose()?,
                Err(_) => None,
            },
            refusal: answer.as_ref().err().map(bytes).transpose()?,
        };
        same = prior.is_some_and(|(old, _)| {
            (&old.answer, &old.refusal) == (&decision.answer, &decision.refusal)
        });
        reads.decide(key, bytes(&decision)?)?;
    }
    Ok(Run {
        answer,
        executed: true,
        same,
    })
}

/// Reads `field` of `row` through `fetch`, with the value as stored.
pub(super) fn field<R: WorthRow, T: FieldType, const I: u16>(
    fetch: &mut Fetch<'_>,
    layout: &EntityLayout,
    row: EntityId,
    field: FieldRef<R, T, I>,
) -> Result<(T, Option<Value>), Unproduced> {
    let slot = layout.slot(field.index()).map_err(refusal)?;
    let cell = fetch(Request::Field(row, slot.aspect))?;
    let value = slot.value(&cell).map_err(refusal)?;
    let read = T::read_slot(value.as_ref(), field.name()).map_err(refusal)?;
    Ok((read, value))
}

pub(super) fn linked<T: FieldType>(
    fetch: &mut Fetch<'_>,
    from: EntityId,
    link: LinkedInput,
) -> Result<Option<T>, Unproduced> {
    let values = fetch(Request::Linked(from, link))?;
    let value = values.first().map(T::from_value);
    value.transpose().map_err(refusal)
}

pub(super) fn denied<T>(fetch: &mut Fetch<'_>) -> Result<T, Unproduced> {
    fetch(Request::Denied)?;
    Err(Unproduced::refused("undeclared settled input"))
}

/// The cell a tracked read found, empty where there is none.
pub(super) fn values(cell: Option<Arc<[Value]>>) -> Vec<Value> {
    cell.as_deref().unwrap_or_default().to_vec()
}
