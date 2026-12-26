//! The fields of a canonical observation. Keep operands for disclosed
//! comparisons and the exact route for registration after a cold hit.
use crate::Error;
use std::collections::BTreeSet;
use worth_id::{usize_to_u64, EntityId, SchemaAspectId, TableId};
use worth_query_decl::ProgramDecl;
use worth_relational::RecordedRead as Read;
use worth_value::{InlineBytes, Value};

type Columns = BTreeSet<SchemaAspectId>;

fn columns(out: &mut Vec<Value>, fields: &Columns) {
    out.push(Value::UInt(usize_to_u64(fields.len())));
    out.extend(fields.iter().map(|a| Value::UInt(a.get().into())));
}
fn bytes(value: &[u8]) -> Result<Value, Error> {
    Ok(Value::Bytes(InlineBytes::try_new(value)?))
}

pub(super) fn encode(out: &mut Vec<Value>, read: &Read) -> Result<(), Error> {
    use Value::{Bool, Entity, Text, UInt};
    match read {
        Read::HeldName(id) => out.extend([Text("held_name".into()), Entity(*id)]),
        Read::Resolution(name, selection) => {
            out.push(Value::name(*name));
            super::names::encode(selection, out)?;
        }
        Read::Row { row, aspects } => {
            out.push(Entity(*row));
            out.extend(aspects.iter().map(|a| UInt(a.get().into())));
        }
        Read::Table { table, aspects } => {
            out.extend([Text("table".into()), UInt(table.get().into())]);
            columns(out, aspects);
        }
        Read::Relation { relation } => {
            out.extend([Text("relation".into()), UInt((*relation).into())])
        }
        Read::Neighbours {
            relation,
            owner,
            incoming,
            limit,
        } => out.extend([
            Text("neighbours".into()),
            UInt((*relation).into()),
            Entity(*owner),
            Bool(*incoming),
            UInt(usize_to_u64(*limit)),
        ]),
        Read::NeighbourBatch {
            relation,
            sources,
            incoming,
            limit,
            projected,
            target,
        } => {
            out.extend([
                Text("batch".into()),
                UInt((*relation).into()),
                Bool(*incoming),
                UInt(usize_to_u64(*limit)),
                UInt(target.get().into()),
                UInt(usize_to_u64(sources.len())),
            ]);
            out.extend(sources.iter().copied().map(Entity));
            columns(out, projected);
        }
        Read::Output {
            producer,
            row,
            aspect,
        } => out.extend([
            Text("output".into()),
            Text((*producer).into()),
            Entity(*row),
            UInt(aspect.get().into()),
        ]),
        Read::Index {
            index,
            table,
            projected,
        } => {
            out.extend([
                Text("index".into()),
                Text((*index).into()),
                UInt(table.get().into()),
            ]);
            columns(out, projected);
        }
        Read::Area {
            aspect,
            partition,
            corners: (lo, hi),
            index,
            table,
            operands,
            projected,
        } => {
            out.extend([
                Text("area".into()),
                Text((*index).into()),
                UInt(table.get().into()),
                UInt(aspect.get().into()),
                bytes(partition)?,
                bytes(operands)?,
            ]);
            out.extend(lo.iter().chain(hi).copied().map(UInt));
            columns(out, projected);
        }
        Read::Query {
            selector,
            table,
            operands,
            projected,
        } => {
            out.extend([
                Text("query".into()),
                Text((*selector).into()),
                UInt(table.get().into()),
                bytes(operands)?,
            ]);
            columns(out, projected);
        }
        Read::Pairs { producer, operands } => out.extend([
            Text("pairs".into()),
            Text((*producer).into()),
            bytes(operands)?,
        ]),
        Read::Coverage {
            producer,
            partition,
        } => {
            out.extend([
                Text("coverage".into()),
                Text((*producer).into()),
                Bool(partition.is_some()),
            ]);
            if let Some(key) = partition {
                out.push(bytes(key)?);
            }
        }
    }
    Ok(())
}

pub(super) struct Fields<'a>(pub(super) &'a [Value]);
impl<'a> Fields<'a> {
    fn next(&mut self) -> Option<&'a Value> {
        self.0.split_off_first()
    }
    pub(super) fn uint(&mut self) -> Option<u64> {
        let Value::UInt(n) = self.next()? else {
            return None;
        };
        Some(*n)
    }
    fn id(&mut self) -> Option<u32> {
        self.uint()?.try_into().ok()
    }
    fn flag(&mut self) -> Option<bool> {
        let Value::Bool(b) = self.next()? else {
            return None;
        };
        Some(*b)
    }
    fn text(&mut self) -> Option<&'a str> {
        let Value::Text(name) = self.next()? else {
            return None;
        };
        Some(name)
    }
    fn bytes(&mut self) -> Option<Vec<u8>> {
        let Value::Bytes(b) = self.next()? else {
            return None;
        };
        Some(b.as_bytes().to_vec())
    }
    pub(super) fn entity(&mut self) -> Option<EntityId> {
        let Value::Entity(id) = self.next()? else {
            return None;
        };
        Some(*id)
    }
    pub(super) fn len(&mut self) -> Option<usize> {
        self.uint()?.try_into().ok()
    }
    fn columns(&mut self) -> Option<Columns> {
        let count = self.len()?;
        let columns = (0..count)
            .map(|_| self.id().map(SchemaAspectId::new))
            .collect::<Option<Columns>>()?;
        // Duplicate fields would undercharge the encoded projection.
        (columns.len() == count).then_some(columns)
    }
    fn corner(&mut self) -> Option<[u64; 3]> {
        Some([self.uint()?, self.uint()?, self.uint()?])
    }

    pub(super) fn read(&mut self, p: &ProgramDecl) -> Option<Decoded> {
        // No observation begins with an unsigned integer, so the
        // projected aspects end exactly at the next observation.
        if let [Value::Entity(row), rest @ ..] = self.0 {
            self.0 = rest;
            let mut aspects = Columns::new();
            while matches!(self.0.first(), Some(Value::UInt(_))) {
                if !aspects.insert(SchemaAspectId::new(self.id()?)) {
                    return None;
                }
            }
            return Some(Decoded::Installed(Read::Row { row: *row, aspects }));
        }
        if let [Value::Name(name), rest @ ..] = self.0 {
            self.0 = rest;
            return Some(Decoded::Installed(Read::Resolution(
                **name,
                super::names::decode(self)?,
            )));
        }
        let tag = self.text()?;
        if let Some(source) = Source::of(tag) {
            return self.named(p, source);
        }
        Some(Decoded::Installed(match tag {
            "held_name" => Read::HeldName(self.entity()?),
            "table" => Read::Table {
                table: TableId::new(self.id()?),
                aspects: self.columns()?,
            },
            "relation" => Read::Relation {
                relation: self.id()?,
            },
            "neighbours" => Read::Neighbours {
                relation: self.id()?,
                owner: self.entity()?,
                incoming: self.flag()?,
                limit: self.len()?,
            },
            "batch" => Read::NeighbourBatch {
                relation: self.id()?,
                incoming: self.flag()?,
                limit: self.len()?,
                target: TableId::new(self.id()?),
                sources: (0..self.len()?)
                    .map(|_| self.entity())
                    .collect::<Option<_>>()?,
                projected: self.columns()?,
            },
            _ => return None,
        }))
    }
    fn named(&mut self, p: &ProgramDecl, source: Source) -> Option<Decoded> {
        let name = source.resolve(p, self.text()?);
        // Parse every operand even when the declaration has gone.
        let read = match source {
            Source::Output => {
                let row = self.entity()?;
                let aspect = SchemaAspectId::new(self.id()?);
                name.map(|producer| Read::Output {
                    producer,
                    row,
                    aspect,
                })
            }
            Source::Index => {
                let table = TableId::new(self.id()?);
                let projected = self.columns()?;
                name.map(|index| Read::Index {
                    index,
                    table,
                    projected,
                })
            }
            Source::Area => {
                let table = TableId::new(self.id()?);
                let aspect = SchemaAspectId::new(self.id()?);
                let partition = self.bytes()?;
                let operands = self.bytes()?;
                let corners = (self.corner()?, self.corner()?);
                let projected = self.columns()?;
                name.map(|index| Read::Area {
                    index,
                    table,
                    aspect,
                    partition,
                    operands,
                    corners,
                    projected,
                })
            }
            Source::Query => {
                let table = TableId::new(self.id()?);
                let operands = self.bytes()?;
                let projected = self.columns()?;
                name.map(|selector| Read::Query {
                    selector,
                    table,
                    operands,
                    projected,
                })
            }
            Source::Pairs => {
                let operands = self.bytes()?;
                name.map(|producer| Read::Pairs { producer, operands })
            }
            Source::Coverage => {
                let partition = if self.flag()? {
                    Some(self.bytes()?)
                } else {
                    None
                };
                name.map(|producer| Read::Coverage {
                    producer,
                    partition,
                })
            }
        };
        Some(read.map_or(Decoded::Uninstalled, Decoded::Installed))
    }
}

pub(super) enum Decoded {
    Installed(Read),
    Uninstalled,
}

enum Source {
    Output,
    Index,
    Area,
    Query,
    Pairs,
    Coverage,
}

impl Source {
    fn of(tag: &str) -> Option<Self> {
        Some(match tag {
            "output" => Self::Output,
            "index" => Self::Index,
            "area" => Self::Area,
            "query" => Self::Query,
            "pairs" => Self::Pairs,
            "coverage" => Self::Coverage,
            _ => return None,
        })
    }

    fn resolve(&self, p: &ProgramDecl, name: &str) -> Option<&'static str> {
        let parts = p.parts();
        match self {
            Self::Output => Some(super::producer(p, name)?.name()),
            Self::Index | Self::Area => Some(p.indexes().iter().find(|i| i.name() == name)?.name()),
            Self::Query => Some(parts.queries.iter().find(|q| q.name() == name)?.name()),
            Self::Pairs => Some(
                parts
                    .pair_producers
                    .iter()
                    .find(|r| r.name() == name)?
                    .name(),
            ),
            Self::Coverage => parts
                .path_producers
                .iter()
                .map(|r| r.name())
                .chain(parts.pair_producers.iter().map(|r| r.name()))
                .find(|n| *n == name),
        }
    }
}

/// After the stamps only tags and declaration names are text. Consume
/// each name with its tag, even if the name itself is a tag. Other
/// operands, including spilled bytes, need never be materialized.
pub(super) fn installed(p: &ProgramDecl, row: &worth_relational::StoredCell, start: usize) -> bool {
    let mut fields = (start..row.len()).map(|i| row.field(i));
    while let Some(field) = fields.next() {
        if let Some(Value::Text(tag)) = field
            && let Some(source) = Source::of(tag)
            && !matches!(fields.next(), Some(Some(Value::Text(name))) if source.resolve(p, name).is_some())
        {
            return false;
        }
    }
    true
}
