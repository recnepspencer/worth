//! Durable memo rows bind a recipe, audience, footprint and producing
//! commit to a typed output and its observations. Maintenance can check
//! the declaration without reading a spilled output.

mod inputs;
mod names;
use inputs::Coordinate;
pub(crate) use inputs::{subject, Input};
use std::collections::BTreeSet;

use worth_id::{BranchId, CommitId, Derivation, Domain, ScopeKey};
use worth_query_decl::{ProducerDecl, ProgramDecl};
use worth_relational::{MemoStanding, StoredCell};
use worth_value::{InlineBytes, Value};

use super::{Cached, MemoField, Probe};
use crate::Error;

/// A slot binds recipe, program, posture and footprint. Nonempty direct
/// footprints also bind the relation epoch. Slots are claimed in this order.
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) struct MemoBinding([u8; 32]);

impl MemoBinding {
    pub(crate) const fn new(digest: [u8; 32]) -> Self {
        Self(digest)
    }

    pub(crate) const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// The row of `cached`, an answer of `decl` checked at commit `at` of
/// `branch`.
pub(crate) fn encode(
    program: &ProgramDecl,
    decl: ProducerDecl,
    (binding, branch): (MemoBinding, BranchId),
    (at, cached): (CommitId, &Cached),
    subject: Option<([u8; 32], Coordinate)>,
    fields: &BTreeSet<MemoField>,
) -> Result<Vec<Value>, Error> {
    let digest = |bytes: [u8; 32]| InlineBytes::from_array(&bytes);
    let mut row = vec![
        Value::Bytes(digest(binding.0)),
        Value::UInt(branch.get()),
        Value::Bytes(digest(at.to_bytes())),
        Value::Bytes(digest(generation(program, decl))),
        (*cached.value).clone(),
        inputs::pack(&cached.inputs)?,
    ];
    if let Some((audience, (id, index))) = subject {
        row.extend([
            Value::Bytes(digest(audience)),
            Value::Entity(id),
            Value::UInt(worth_id::usize_to_u64(index)),
        ]);
    }
    encode_dependencies(program, decl, fields, &mut row)?;
    Ok(row)
}

/// The answer in `row` if it is the slot's own and `program` still declares
/// what it depends on. Its validity is the caller's to check.
pub(crate) fn decode(
    program: &ProgramDecl,
    binding: MemoBinding,
    row: &[Value],
) -> Option<(CommitId, Value, BTreeSet<Input>, BTreeSet<MemoField>)> {
    let [Value::Bytes(bound), Value::UInt(_), Value::Bytes(at), Value::Bytes(_), output, tail @ ..] =
        row
    else {
        return None;
    };
    if bound.as_bytes() != binding.as_bytes() {
        return None;
    }
    let (inputs, fields) = metadata(program, tail)?;
    Some((
        CommitId::from_bytes(at.as_bytes().try_into().ok()?),
        output.clone(),
        inputs,
        fields,
    ))
}

type Tail<'a, 'v> = &'a [Option<&'v Value>];

fn trace<'a, 'v>(tail: Tail<'a, 'v>) -> Option<(BTreeSet<Input>, Tail<'a, 'v>)> {
    // A witness starts with Entity, UInt. Consume the fixed input slot
    // before looking for the optional audience, entity and field.
    let (inputs, tail) = match tail {
        [Some(Value::Bytes(bytes)), rest @ ..] => (inputs::unpack(bytes.as_bytes())?, rest),
        [None, rest @ ..] => (BTreeSet::new(), rest),
        _ => return Some((BTreeSet::new(), tail)),
    };
    let deps = match tail {
        [Some(Value::Bytes(_)), Some(Value::Entity(_)), Some(Value::UInt(_)), rest @ ..] => rest,
        other => other,
    };
    Some((inputs, deps))
}

pub(crate) fn metadata(
    program: &ProgramDecl,
    tail: &[Value],
) -> Option<(BTreeSet<Input>, BTreeSet<MemoField>)> {
    let tail: Vec<_> = tail.iter().map(Some).collect();
    let (inputs, rest) = trace(&tail)?;
    Some((inputs, decode_dependencies(program, rest)?))
}

/// The identity every durable row of `decl` under `program` carries. It
/// covers what a slot binds of the two, so rows of any other generation
/// are in slots no reading opens again. A digest: it names neither.
fn generation(program: &ProgramDecl, decl: ProducerDecl) -> [u8; 32] {
    let output = decl.output();
    Derivation::new(Domain::Memo)
        .framed(program.name().as_bytes())
        .u64(u64::from(program.version()))
        .framed(decl.name().as_bytes())
        .u64(u64::from(decl.version()))
        .framed(output.namespace().as_bytes())
        .u64(u64::from(output.version()))
        .u64(output.schema_digest())
        .finish()
}

/// How durable rows stand under `program`.
pub(crate) fn standing_under(program: &ProgramDecl) -> impl Fn(&StoredCell) -> MemoStanding + '_ {
    let generations: BTreeSet<_> = (program.parts().producers.iter())
        .map(|decl| generation(program, *decl))
        .collect();
    move |row| {
        let digest = |at| -> Option<[u8; 32]> {
            let Some(Value::Bytes(bytes)) = row.field(at) else {
                return None;
            };
            bytes.as_bytes().try_into().ok()
        };
        let (Some(Value::UInt(branch)), Some(at), Some(written_by)) =
            (row.field(1), digest(2), digest(3))
        else {
            return MemoStanding::Superseded;
        };
        let tail: Vec<_> = (5..row.len()).map(|at| row.field(at)).collect();
        let answers = trace(&tail)
            .and_then(|(_, deps)| decode_dependencies(program, deps))
            .is_some();
        match generations.contains(&written_by) && answers {
            true => MemoStanding::Computed {
                branch: BranchId::new(*branch),
                at: CommitId::from_bytes(at),
            },
            false => MemoStanding::Superseded,
        }
    }
}

/// The producer `program` declares as `name`.
pub(crate) fn producer(program: &ProgramDecl, name: &str) -> Option<ProducerDecl> {
    let mut producers = program.parts().producers.iter();
    producers.find(|p| p.name() == name).copied()
}

/// Appends `deps` as ordinary typed fields. The enclosing slot binds
/// program and audience. Each child binds its own recipe version
/// and output identity. Fieldless types can share a schema digest.
fn encode_dependencies(
    program: &ProgramDecl,
    decl: ProducerDecl,
    deps: &BTreeSet<MemoField>,
    row: &mut Vec<Value>,
) -> Result<(), Error> {
    for dep in deps {
        let mut bind = |name: &'static str| -> Result<(), Error> {
            let decl = producer(program, name).ok_or(Error::Undeclared { name })?;
            row.push(Value::Text(name.into()));
            row.push(Value::UInt(decl.version().into()));
            row.push(Value::UInt(decl.output().identity_tag()));
            Ok(())
        };
        match dep {
            MemoField::Witness {
                entity,
                scope,
                needed: (builtin, domain),
            } => {
                row.extend([
                    Value::Entity(*entity),
                    Value::UInt(scope.get()),
                    Value::UInt(*builtin),
                    Value::UInt(worth_id::usize_to_u64(domain.len())),
                ]);
                row.extend(domain.iter().copied().map(Value::UInt));
            }
            MemoField::Batch {
                relation,
                sources,
                incoming,
                targets,
                ..
            } => {
                // The durable tail carries owner prefixes and projected targets.
                for owner in sources {
                    row.extend([
                        Value::UInt(u64::MAX),
                        Value::Text((*relation).into()),
                        Value::Entity(*owner),
                        Value::Bool(*incoming),
                    ]);
                }
                row.extend([
                    Value::Text(decl.name().into()),
                    Value::UInt(decl.version().into()),
                    Value::UInt(decl.output().identity_tag()),
                ]);
                row.extend([Value::Text("".into()), Value::Bool(true)]);
                row.extend(targets.iter().copied().map(Value::Entity));
            }
            MemoField::Incident {
                relation,
                owner,
                incoming,
                limit,
            } => {
                row.extend([
                    Value::UInt(worth_id::usize_to_u64(*limit)),
                    Value::Text((*relation).into()),
                    Value::Entity(*owner),
                    Value::Bool(*incoming),
                ]);
            }
            MemoField::Resolution(name, selection) => {
                row.push(Value::name(*name));
                names::encode(selection, row)?;
            }
            MemoField::HeldName(id) => row.extend([Value::Bool(true), Value::Entity(*id)]),
            MemoField::Output(name, id) => {
                bind(name)?;
                row.push(Value::Entity(*id));
            }
            MemoField::Reading {
                producer,
                relation,
                rows,
            } => {
                bind(producer)?;
                row.push(Value::Text(relation.unwrap_or_default().into()));
                row.push(Value::Bool(rows.is_some()));
                row.extend(rows.iter().flatten().copied().map(Value::Entity));
            }
            MemoField::Predicate(selector, bytes) => {
                let (kind, name) = match selector {
                    Probe::Spatial(name) => (0, *name),
                    Probe::Query(name) => (1, *name),
                    Probe::Pairs(name) => (2, *name),
                };
                row.push(Value::Int(kind));
                row.push(Value::Text(name.into()));
                row.push(Value::Bytes(InlineBytes::try_new(bytes.clone())?));
            }
        }
    }
    Ok(())
}

fn decode_witness<'a, 'v>(
    tail: &'a [Option<&'v Value>],
) -> Option<(MemoField, &'a [Option<&'v Value>])> {
    let [Some(Value::Entity(entity)), Some(Value::UInt(scope)), Some(Value::UInt(builtin)), Some(Value::UInt(len)), rest @ ..] =
        tail
    else {
        return None;
    };
    let (domain, rest) = rest.split_at_checked(usize::try_from(*len).ok()?)?;
    let domain: Option<Vec<u64>> = (domain.iter())
        .map(|field| match field {
            Some(Value::UInt(id)) => Some(*id),
            _ => None,
        })
        .collect();
    let witness = MemoField::Witness {
        entity: *entity,
        scope: ScopeKey::__from_raw_storage(*scope),
        needed: (*builtin, domain?),
    };
    Some((witness, rest))
}

/// The dependencies `encode_dependencies` wrote, unless `program` declares
/// one of them otherwise or no longer. A field is `None` while its bytes are
/// spilled. Standing checks can omit predicate and name operands.
fn decode_dependencies(
    program: &ProgramDecl,
    mut tail: &[Option<&Value>],
) -> Option<BTreeSet<MemoField>> {
    let mut deps = BTreeSet::new();
    while !tail.is_empty() {
        if let [Some(Value::Name(name)), rest @ ..] = tail {
            let (selection, rest) = names::decode(rest)?;
            deps.insert(MemoField::Resolution(**name, selection));
            tail = rest;
            continue;
        }
        if let [Some(Value::Bool(true)), Some(Value::Entity(id)), rest @ ..] = tail {
            deps.insert(MemoField::HeldName(*id));
            tail = rest;
            continue;
        }
        if let [Some(Value::Entity(_)), ..] = tail {
            let (witness, rest) = decode_witness(tail)?;
            deps.insert(witness);
            tail = rest;
            continue;
        }
        if let [Some(Value::UInt(limit)), Some(Value::Text(name)), Some(Value::Entity(owner)), Some(Value::Bool(incoming)), rest @ ..] =
            tail
        {
            let relation = program
                .parts()
                .relations
                .iter()
                .find(|r| r.name() == name.as_ref())?
                .name();
            deps.insert(MemoField::Incident {
                relation,
                owner: *owner,
                incoming: *incoming,
                limit: usize::try_from(*limit).ok()?,
            });
            tail = rest;
            continue;
        }
        if let [Some(Value::Int(kind)), Some(Value::Text(name)), operands @ (None | Some(Value::Bytes(_))), rest @ ..] =
            tail
        {
            let operands = match operands {
                Some(Value::Bytes(bytes)) => bytes.as_bytes().to_vec(),
                _ => Vec::new(),
            };
            let parts = program.parts();
            let named = |declared: &&'static str| *declared == name.as_ref();
            let selector = match kind {
                0 => Probe::Spatial(program.indexes().iter().map(|i| i.name()).find(named)?),
                1 => Probe::Query(parts.queries.iter().map(|q| q.name()).find(named)?),
                2 => Probe::Pairs(parts.pair_producers.iter().map(|p| p.name()).find(named)?),
                _ => return None,
            };
            deps.insert(MemoField::Predicate(selector, operands));
            tail = rest;
            continue;
        }
        let [Some(Value::Text(name)), Some(Value::UInt(version)), Some(Value::UInt(schema)), rest @ ..] =
            tail
        else {
            return None;
        };
        let decl = producer(program, name)?;
        if *version != u64::from(decl.version()) || *schema != decl.output().identity_tag() {
            return None;
        }
        let dep = match rest {
            [Some(Value::Entity(id)), remaining @ ..] if decl.is_required() => {
                tail = remaining;
                MemoField::Output(decl.name(), *id)
            }
            [Some(Value::Text(relation)), Some(Value::Bool(named)), remaining @ ..] => {
                let relation = if relation.is_empty() {
                    None
                } else {
                    Some(
                        program
                            .parts()
                            .relations
                            .iter()
                            .find(|r| r.name() == relation.as_ref())?
                            .name(),
                    )
                };
                tail = remaining;
                let mut rows = named.then(Vec::new);
                while let [Some(Value::Entity(id)), remaining @ ..] = tail {
                    rows.as_mut()?.push(*id);
                    tail = remaining;
                }
                MemoField::Reading {
                    producer: decl.name(),
                    relation,
                    rows,
                }
            }
            _ => return None,
        };
        deps.insert(dep);
    }
    Some(deps)
}
