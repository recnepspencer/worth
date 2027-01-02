//! The fields of a canonical observation. Keep operands for disclosed
//! comparisons and the exact route for registration after a cold hit.
mod names;
mod page;

use super::RecordedRead as Read;
use crate::{Error, FieldSelection, StoredCell};
use std::collections::BTreeSet;
use worth_id::{usize_to_u64, EntityId, SchemaAspectId, TableId};
use worth_value::{RawBytes, Value};

type Columns = BTreeSet<SchemaAspectId>;

fn columns(out: &mut Vec<Value>, fields: &Columns) {
    out.push(Value::UInt(usize_to_u64(fields.len())));
    out.extend(fields.iter().map(|a| Value::UInt(a.get().into())));
}
fn selection(out: &mut Vec<Value>, fields: &FieldSelection) {
    match fields {
        FieldSelection::Whole => out.push(Value::UInt(0)),
        FieldSelection::Fields(ids) => {
            out.push(Value::UInt(1));
            columns(out, ids);
        }
    }
}
fn bytes(value: &[u8]) -> Result<Value, Error> {
    Ok(Value::Bytes(RawBytes::try_new(value)?))
}

impl Read {
    /// Appends the fields of this observation to a stored row.
    pub fn encode(&self, out: &mut Vec<Value>) -> Result<(), Error> {
        use Value::{Bool, Entity, Text, UInt};
        match self {
            Read::Asked {
                recipe,
                question,
                answer_digest,
            } => {
                out.extend([
                    Text("asked".into()),
                    Text(recipe.name.into()),
                    Value::Bytes(question.clone()),
                    bytes(answer_digest)?,
                ]);
            }
            Read::Lineage(name, scheme) => out.extend([
                Text("lineage".into()),
                Value::name(*name),
                Value::UInt(u64::from(*scheme)),
            ]),
            Read::HeldName(id) => out.extend([Text("held_name".into()), Entity(*id)]),
            Read::Resolution(name, selection) => {
                out.extend([Text("resolution".into()), Value::name(*name)]);
                names::encode(selection, out)?;
            }
            Read::Witness {
                subject,
                table,
                selected,
            } => out.extend([
                Text("witness".into()),
                Entity(*subject),
                UInt(table.get().into()),
                Bool(*selected),
            ]),
            Read::Group {
                table,
                aspect,
                owner,
                key,
            } => out.extend([
                Text("group".into()),
                UInt(table.get().into()),
                UInt(aspect.get().into()),
                Entity(*owner),
                bytes(key)?,
            ]),
            Read::Row { row, aspects } => {
                out.extend([Text("row".into()), Entity(*row)]);
                selection(out, aspects);
            }
            Read::Table {
                table,
                aspects,
                outputs,
            } => {
                out.extend([Text("table".into()), UInt(table.get().into())]);
                selection(out, aspects);
                columns(out, outputs);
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
                selection(out, projected);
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
                selection(out, projected);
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
                selection(out, projected);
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
                selection(out, projected);
            }
            Read::Pairs {
                producer,
                operands,
                routes,
            } => {
                out.extend([
                    Text("pairs".into()),
                    Text((*producer).into()),
                    bytes(operands)?,
                ]);
                routes.encode(out);
            }
            Read::Coverage {
                producer,
                partition,
                routes,
            } => {
                out.extend([
                    Text("coverage".into()),
                    Text((*producer).into()),
                    Bool(partition.is_some()),
                ]);
                if let Some((side, key)) = partition {
                    out.extend([UInt(usize_to_u64(*side)), Entity(*key)]);
                }
                routes.encode(out);
            }
        }
        Ok(())
    }
}

/// What is left to read of the fields observations were stored in.
pub struct StoredReads<'a>(&'a [Value]);
impl<'a> StoredReads<'a> {
    pub fn new(fields: &'a [Value]) -> Self {
        Self(fields)
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// An answer lookup shares its tag with the disclosure witnesses stored
    /// before it. Its fourth field is a flag where theirs is a rights mask.
    pub fn at_answer_lookup(&self) -> bool {
        matches!(
            self.0,
            [Value::Text(tag), Value::Entity(_), Value::UInt(_), Value::Bool(_), ..]
                if tag.as_ref() == "witness"
        )
    }
    /// Whether the next field is `tag`, which it then takes.
    pub fn tagged(&mut self, tag: &str) -> bool {
        let tagged = matches!(self.0.first(), Some(Value::Text(name)) if name.as_ref() == tag);
        if tagged {
            self.next();
        }
        tagged
    }
    fn next(&mut self) -> Option<&'a Value> {
        self.0.split_off_first()
    }
    pub fn uint(&mut self) -> Option<u64> {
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
    pub(crate) fn bytes(&mut self) -> Option<Vec<u8>> {
        let Value::Bytes(b) = self.next()? else {
            return None;
        };
        Some(b.as_bytes().to_vec())
    }
    pub fn entity(&mut self) -> Option<EntityId> {
        let Value::Entity(id) = self.next()? else {
            return None;
        };
        Some(*id)
    }
    pub fn len(&mut self) -> Option<usize> {
        self.uint()?.try_into().ok()
    }
    fn columns(&mut self) -> Option<Columns> {
        let count = self.len()?;
        let mut columns = Columns::new();
        for _ in 0..count {
            let id = SchemaAspectId::new(self.id()?);
            if columns.last().is_some_and(|last| *last >= id) {
                return None;
            }
            columns.insert(id);
        }
        Some(columns)
    }
    fn selection(&mut self) -> Option<FieldSelection> {
        match self.uint()? {
            0 => Some(FieldSelection::Whole),
            1 => Some(FieldSelection::Fields(self.columns()?)),
            _ => None,
        }
    }
    fn corner(&mut self) -> Option<[u64; 3]> {
        Some([self.uint()?, self.uint()?, self.uint()?])
    }

    /// The next observation, or `None` where the fields are corrupt.
    /// `installed` answers the name a source is still declared by.
    pub fn read(
        &mut self,
        installed: &Installed<'_>,
        lookup: &dyn Fn(&str) -> Option<super::RecipeStamp>,
    ) -> Option<DecodedRead> {
        let tag = self.text()?;
        if let Some(source) = ReadSource::of(tag) {
            return self.named(installed, source);
        }
        Some(DecodedRead::Installed(match tag {
            "asked" => {
                let Some(recipe) = lookup(self.text()?) else {
                    return Some(DecodedRead::Uninstalled);
                };
                let Value::Bytes(question) = self.next()? else {
                    return None;
                };
                if question.len() > super::RecipeStamp::MAX_QUESTION_BYTES {
                    return None;
                }
                Read::Asked {
                    recipe,
                    question: question.clone(),
                    answer_digest: self.bytes()?.try_into().ok()?,
                }
            }
            "witness" => Read::Witness {
                subject: self.entity()?,
                table: TableId::new(self.id()?),
                selected: self.flag()?,
            },
            "group" => Read::Group {
                table: TableId::new(self.id()?),
                aspect: SchemaAspectId::new(self.id()?),
                owner: self.entity()?,
                key: self.bytes()?,
            },
            "row" => Read::Row {
                row: self.entity()?,
                aspects: self.selection()?,
            },
            "resolution" => {
                let Value::Name(name) = self.next()? else {
                    return None;
                };
                Read::Resolution(**name, names::decode(self)?)
            }
            "lineage" => {
                let Value::Name(name) = self.next()? else {
                    return None;
                };
                Read::Lineage(**name, self.id()?)
            }
            "held_name" => Read::HeldName(self.entity()?),
            "table" => Read::Table {
                table: TableId::new(self.id()?),
                aspects: self.selection()?,
                outputs: self.columns()?,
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
                projected: self.selection()?,
            },
            _ => return None,
        }))
    }
    fn named(&mut self, installed: &Installed<'_>, source: ReadSource) -> Option<DecodedRead> {
        let name = installed(source, self.text()?);
        // Parse every operand even when the declaration has gone.
        let read = match source {
            ReadSource::Output => {
                let row = self.entity()?;
                let aspect = SchemaAspectId::new(self.id()?);
                name.map(|producer| Read::Output {
                    producer,
                    row,
                    aspect,
                })
            }
            ReadSource::Index => {
                let table = TableId::new(self.id()?);
                let projected = self.selection()?;
                name.map(|index| Read::Index {
                    index,
                    table,
                    projected,
                })
            }
            ReadSource::Area => {
                let table = TableId::new(self.id()?);
                let aspect = SchemaAspectId::new(self.id()?);
                let partition = self.bytes()?;
                let operands = self.bytes()?;
                let corners = (self.corner()?, self.corner()?);
                let projected = self.selection()?;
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
            ReadSource::Query => {
                let table = TableId::new(self.id()?);
                let operands = self.bytes()?;
                let projected = self.selection()?;
                name.map(|selector| Read::Query {
                    selector,
                    table,
                    operands,
                    projected,
                })
            }
            ReadSource::Pairs => self.pairs(name)?,
            ReadSource::Coverage => self.coverage(name)?,
        };
        Some(read.map_or(DecodedRead::Uninstalled, DecodedRead::Installed))
    }
}

/// The name `source` is declared by, if the program still declares it.
type Installed<'a> = dyn Fn(ReadSource, &str) -> Option<&'static str> + 'a;

pub enum DecodedRead {
    Installed(Read),
    Uninstalled,
}

/// What declares the name an observation carries.
#[derive(Clone, Copy)]
pub enum ReadSource {
    Output,
    Index,
    Area,
    Query,
    Pairs,
    Coverage,
}

impl ReadSource {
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
}

/// After the stamps only tags and declaration names are text. Consume
/// each name with its tag, even if the name itself is a tag. Other
/// operands, including spilled bytes, need never be materialized.
pub fn reads_installed(row: &StoredCell, start: usize, installed: &Installed<'_>) -> bool {
    let mut fields = (start..row.len()).map(|i| row.field(i));
    while let Some(field) = fields.next() {
        if matches!(field, Some(Value::Text(tag)) if tag.as_ref() == "asked") {
            // Its validated recipe stamp precedes the observations.
            fields.next();
            continue;
        }
        if let Some(Value::Text(tag)) = field
            && let Some(source) = ReadSource::of(tag)
            && !matches!(fields.next(), Some(Some(Value::Text(name))) if installed(source, name).is_some())
        {
            return false;
        }
    }
    true
}
