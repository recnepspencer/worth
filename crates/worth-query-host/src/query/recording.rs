//! A page and the predicate that decided it, even when it was empty.
//! The ordered scan can narrow a writer's physical gap to its last key.
use super::{access::RowSource, execute, Pinned, QueryCall, QueryPage, QueryParam};
use crate::Error;
use worth_relational::{FieldSelection, ReadSession, RecordedRead, RecordedReads, Tx};
use worth_value::{decode_admitted, encode_column, DecodeBudget, KeyRange, Value};

type Operands = Vec<(bool, Vec<Value>)>;

pub(crate) fn parameters(bytes: &[u8]) -> Result<Vec<QueryParam>, Error> {
    let encoded: Operands = decode_admitted(bytes, DecodeBudget::STORED)?;
    Ok(encoded
        .into_iter()
        .map(|(membership, mut values)| {
            if membership {
                QueryParam::In(values)
            } else {
                QueryParam::Scalar(values.pop())
            }
        })
        .collect())
}

pub(crate) fn recorded<E>(
    pinned: &Pinned,
    call: QueryCall<'_>,
    admit: impl Fn(&'static str, &[usize]) -> Result<(), Error>,
) -> Result<(QueryPage<E>, Reading), Error> {
    let params: Operands = call
        .params
        .iter()
        .map(|param| match param {
            QueryParam::Scalar(value) => (false, value.iter().cloned().collect()),
            QueryParam::In(values) => (true, values.clone()),
        })
        .collect();
    let operands = encode_column(&params)?.into_vec();
    execute(pinned, &call, admit, |matcher, source, ranges| {
        let mut session = ReadSession::default();
        session.observe(RecordedRead::Query {
            selector: matcher.decl.name(),
            table: matcher.layout.table(),
            operands: operands.clone(),
            projected: FieldSelection::Fields(matcher.aspects()?.into_iter().collect()),
        });
        Ok(Reading {
            reads: session.finish(),
            fields: matcher.selection().1.to_vec(),
            source,
            ranges,
        })
    })
}

pub(crate) struct Reading {
    pub(crate) reads: RecordedReads,
    pub(crate) fields: Vec<usize>,
    source: RowSource,
    ranges: Option<Vec<KeyRange>>,
}

impl Reading {
    /// Lower the canonical observation to the writer fence's native
    /// index probes and committed stamps. No row is needed to fence a gap.
    pub(crate) fn fence(self, tx: &mut Tx) -> Result<(), Error> {
        let [RecordedRead::Query {
            table,
            projected: FieldSelection::Fields(fields),
            ..
        }] = self.reads.reads()
        else {
            // An oversized predicate may already have widened.
            let [RecordedRead::Table { table, .. }] = self.reads.reads() else {
                return Err(Error::release_unavailable());
            };
            return Ok(tx.read_table(*table)?);
        };
        let mut reader = tx.field_reader()?;
        let rows = match (self.source, self.ranges) {
            (
                RowSource::Listed {
                    keys,
                    derived: false,
                    ..
                },
                Some(ranges),
            ) => {
                let mut rows = Vec::new();
                for range in ranges {
                    rows.extend(reader.list(keys.aspect, range)?);
                }
                rows
            }
            (
                RowSource::Spatial {
                    predicate,
                    derived: false,
                    ..
                },
                _,
            ) => reader.probe(predicate.aspect(), predicate.into_query(), None)?,
            _ => return Ok(tx.read_table(*table)?),
        };
        Ok(reader.observe(&rows, &fields.iter().copied().collect::<Vec<_>>())?)
    }
}
