//! The graph retains the inputs observed by each callback with its decision.
//! Replay those reads in order to rebuild graph edges even on a cutoff.
use super::*;
use worth_query_decl::WorthBinaryValue;
use worth_value::{decode_admitted, encode_column, DecodeBudget, InlineBytes};

#[derive(Eq, PartialEq, WorthBinaryValue)]
#[worth(namespace = "worth.path.read")]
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
            Self::Members(id, a, key) => Request::Class(
                *id,
                SchemaAspectId::new(*a),
                IndexQuery::Neighbor {
                    key: key.as_bytes().to_vec(),
                    end: Some(key.as_bytes().to_vec()),
                    predecessor: false,
                    inclusive: true,
                },
            ),
        }
    }
}

#[derive(Eq, PartialEq, WorthBinaryValue)]
#[worth(namespace = "worth.path.decision")]
struct Decision {
    observations: Vec<(Read, Vec<Value>)>,
    containers: Vec<EntityId>,
    parent: Option<InlineBytes>,
    open: Option<InlineBytes>,
    refusal: Option<InlineBytes>,
    below: Option<EntityId>,
    declared: bool,
}

fn bytes<T: WorthBinaryValue>(v: &T) -> Result<InlineBytes, Unproduced> {
    InlineBytes::try_new(encode_column(v).map_err(refusal)?.into_vec()).map_err(refusal)
}

pub(super) fn evaluate<W: WorthPathProducer>(
    reads: &mut DerivedReads<'_, '_>,
    route: &mut super::walk::Route<'_, W>,
    at: PathStep<'_, W>,
    visible: BTreeSet<EntityId>,
    key: InlineBytes,
    next: &mut Option<EntityId>,
) -> Result<Option<OpenOf<W::Row>>, Unproduced> {
    let parent = at.parent.map(bytes).transpose()?;
    let prior = reads.path_observation(&key);
    if let Some(raw) = &prior {
        let decision: Decision =
            decode_admitted(raw.as_bytes(), DecodeBudget::STORED).map_err(refusal)?;
        if decision.parent == parent && decision.containers == route.containers {
            let mut same = true;
            for (read, answer) in &decision.observations {
                if fetch(reads, read.request())? != *answer {
                    same = false;
                    break;
                }
            }
            if same {
                if !decision.declared {
                    *next = decision.below;
                }
                reads.observe_path(key, raw.clone())?;
                if let Some(reason) = decision.refusal {
                    let reason: String = decode_admitted(reason.as_bytes(), DecodeBudget::STORED)
                        .map_err(refusal)?;
                    return Err(Unproduced::refused(reason));
                }
                return decision
                    .open
                    .map(|v| decode_admitted(v.as_bytes(), DecodeBudget::STORED))
                    .transpose()
                    .map_err(refusal);
            }
        }
    }
    let mut observations = Vec::new();
    let mut reusable = true;
    let mut access_read = |request: Request| {
        let read = Read::of(&request);
        let answer = fetch(reads, request);
        if let (Some(read), Ok(values)) = (read, &answer) {
            observations.push((read, values.clone()));
        } else {
            reusable = false;
        }
        answer
    };
    let mut access = PathReads {
        inputs: route.inputs,
        visible,
        references: BTreeSet::new(),
        fetch: &mut access_read,
        producer: PhantomData,
    };
    route.stats.executions += 1;
    let (reached, reason) = match (route.decide)(&mut access, at) {
        Ok(reached) => (reached, None),
        Err(error) => (None, Some(error.into_refusal()?)),
    };
    let mut declared = reason.is_some();
    let open = if let Some(reached) = reached {
        match reached.below {
            Below::Declared => declared = true,
            Below::Stop => *next = None,
            Below::Substituted(id) if access.references.contains(&id.id()) => *next = Some(id.id()),
            Below::Substituted(_) => return access.denied(),
        }
        Some(reached.row)
    } else {
        None
    };
    if reusable {
        let decision = Decision {
            observations,
            containers: route.containers.clone(),
            parent,
            refusal: reason.as_ref().map(bytes).transpose()?,
            open: open.as_ref().map(bytes).transpose()?,
            below: if declared { None } else { *next },
            declared,
        };
        if let Some(raw) = prior {
            let old: Decision =
                decode_admitted(raw.as_bytes(), DecodeBudget::STORED).map_err(refusal)?;
            if old.refusal == decision.refusal
                && old.open == decision.open
                && old.below == decision.below
                && old.declared == declared
            {
                route.stats.early_cutoffs += 1;
            }
        }
        reads.observe_path(key, bytes(&decision)?)?;
    }
    match reason {
        Some(reason) => Err(Unproduced::refused(reason)),
        None => Ok(open),
    }
}
