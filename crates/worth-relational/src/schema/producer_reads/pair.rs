//! A join reads the whole right index, so what it finds stays with the
//! engine: a callback names only rows whose witnesses all belong to its pair.
use std::collections::BTreeSet;
use std::sync::Arc;

use worth_id::{EntityId, SchemaAspectId};
use worth_value::Value;

use super::{DerivedReads, ProducerStop};
use crate::rows::{decode_witnesses, out_range, witness_list};
use crate::schema::ProducerDefect;
use crate::schema::{IndexQuery, LinkedInput, PairInputs};

impl DerivedReads<'_, '_> {
    /// Count a decision callback separately from partner search and detail work.
    pub fn record_pair_check(&mut self) {
        *self.pair_checks += 1;
    }

    fn pair_inputs(&mut self) -> Result<Arc<PairInputs>, ProducerStop> {
        let producer = self.schema.producer(self.output);
        match producer.and_then(|(_, decl)| decl.pairs.clone()) {
            Some(pairs) => Ok(pairs),
            None => Err(self.undisclosed_link()),
        }
    }

    /// Engine only: a field an end is joined by, or its undecided status.
    pub fn pair_key(
        &mut self,
        end: EntityId,
        aspect: SchemaAspectId,
    ) -> Result<Option<Arc<[Value]>>, ProducerStop> {
        let pairs = self.pair_inputs()?;
        if !pairs.ends.iter().any(|end| end.reads(aspect)) {
            return Err(self.undisclosed_link());
        }
        self.witnessed_value(end, aspect)
    }

    /// Engine only: every entry of the right index that `query` covers,
    /// whoever owns it. No callback, error or statistic may tell of them.
    pub fn pair_partners(&mut self, query: IndexQuery) -> Result<Vec<EntityId>, ProducerStop> {
        let pairs = self.pair_inputs()?;
        let [_, right] = &pairs.ends;
        self.region(None, right.index, query)
    }

    /// A declared field of a row that whoever sees the pair of the subject
    /// and `partner` sees too. `restricted` admits the payload's inputs.
    pub fn pair_field(
        &mut self,
        partner: EntityId,
        (row, aspect): (EntityId, SchemaAspectId),
        restricted: bool,
    ) -> Result<Option<Arc<[Value]>>, ProducerStop> {
        let pairs = self.pair_inputs()?;
        let declared =
            pairs.fields.contains(&aspect) || (restricted && pairs.detail.contains(&aspect));
        let of_row = (self.schema.aspect(aspect)).is_ok_and(|a| a.table() == row.table());
        if !declared || !of_row || !self.witnesses(partner, row)? {
            return Err(self.undisclosed_link());
        }
        self.stored_field(row, aspect)
    }

    /// The released projection behind a declared link of such a row.
    pub fn pair_linked(
        &mut self,
        partner: EntityId,
        from: EntityId,
        input: LinkedInput,
    ) -> Result<Option<Value>, ProducerStop> {
        self.pair_inputs()?;
        let of_row = (self.schema.relation(input.relation)).is_ok_and(|r| r.from() == from.table());
        if !self.schema.declares_input(self.output, input)
            || input.target != crate::schema::LinkedTarget::Direct
            || !of_row
            || !self.witnesses(partner, from)?
        {
            return Err(self.undisclosed_link());
        }
        let Some(target) = self.sole(&out_range(from, input.relation))? else {
            return Ok(None);
        };
        let released = self.stored_field(target, input.field)?;
        Ok(released.and_then(|cell| cell.first().cloned()))
    }

    /// Whether every witness of `row` is one of the pair's.
    fn witnesses(&mut self, partner: EntityId, row: EntityId) -> Result<bool, ProducerStop> {
        if row == self.subject || row == partner {
            return Ok(true);
        }
        let mut pair = self.authored(self.subject)?;
        pair.extend(self.authored(partner)?);
        let row = self.authored(row)?;
        Ok(!row.is_empty() && row.is_subset(&pair))
    }

    /// The authored rows behind `row`, itself when it is one of them.
    fn authored(&mut self, row: EntityId) -> Result<BTreeSet<EntityId>, ProducerStop> {
        if !self.schema.witnessed(row.table()) {
            return Ok(BTreeSet::from([row]));
        }
        let list = self.tracked(&witness_list(row))?;
        let list = list.as_ref().map(decode_witnesses).transpose();
        let list = list.map_err(|_| self.defect(ProducerDefect::Codec))?;
        Ok(list.into_iter().flatten().collect())
    }
}
