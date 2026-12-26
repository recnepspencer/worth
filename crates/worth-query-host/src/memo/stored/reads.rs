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
    fn index(&mut self, p: &ProgramDecl) -> Option<&'static str> {
        let name = self.text()?;
        Some(p.indexes().iter().find(|i| i.name() == name)?.name())
    }
    fn corner(&mut self) -> Option<[u64; 3]> {
        Some([self.uint()?, self.uint()?, self.uint()?])
    }

    pub(super) fn read(&mut self, p: &ProgramDecl) -> Option<Read> {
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
            return Some(Read::Row { row: *row, aspects });
        }
        Some(match self.text()? {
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
            "output" => Read::Output {
                producer: super::producer(p, self.text()?)?.name(),
                row: self.entity()?,
                aspect: SchemaAspectId::new(self.id()?),
            },
            "index" => Read::Index {
                index: self.index(p)?,
                table: TableId::new(self.id()?),
                projected: self.columns()?,
            },
            "area" => Read::Area {
                index: self.index(p)?,
                table: TableId::new(self.id()?),
                aspect: SchemaAspectId::new(self.id()?),
                partition: self.bytes()?,
                operands: self.bytes()?,
                corners: (self.corner()?, self.corner()?),
                projected: self.columns()?,
            },
            "query" => {
                let name = self.text()?;
                Read::Query {
                    selector: p.parts().queries.iter().find(|q| q.name() == name)?.name(),
                    table: TableId::new(self.id()?),
                    operands: self.bytes()?,
                    projected: self.columns()?,
                }
            }
            "pairs" => {
                let name = self.text()?;
                let producer = p
                    .parts()
                    .pair_producers
                    .iter()
                    .find(|r| r.name() == name)?
                    .name();
                Read::Pairs {
                    producer,
                    operands: self.bytes()?,
                }
            }
            "coverage" => {
                let name = self.text()?;
                let parts = p.parts();
                let producer = parts
                    .path_producers
                    .iter()
                    .map(|r| r.name())
                    .chain(parts.pair_producers.iter().map(|r| r.name()))
                    .find(|n| *n == name)?;
                Read::Coverage {
                    producer,
                    partition: if self.flag()? {
                        Some(self.bytes()?)
                    } else {
                        None
                    },
                }
            }
            _ => return None,
        })
    }
}
