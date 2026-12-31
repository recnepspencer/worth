//! Pure functions of one nominal binary input. The installation and the
//! reader must agree on the Rust type as well as its persisted layout.
use super::{
    refusal::{codec, Engine},
    ProducerStop, SettlementBindings,
};
use std::collections::BTreeMap;
use std::sync::Arc;
use worth_exec::Work;
use worth_query_decl::lowering::SharedDecl;
use worth_query_decl::lowering::WorthShared;
use worth_relational::ProducerDefect;
use worth_value::{decode_admitted, encode_column, DecodeBudget, RawBytes};

type Evaluate = dyn Fn(&[u8], &Work) -> Engine<RawBytes> + Send + Sync;
pub(super) type Evaluations = BTreeMap<&'static str, (SharedDecl, Arc<Evaluate>)>;

impl SettlementBindings {
    pub fn register_shared<Q: WorthShared>(
        &mut self,
        run: fn(&Q, &Work) -> Result<Q::Output, ProducerStop>,
    ) {
        let decl = SharedDecl::of::<Q>();
        let name = decl.input.namespace();
        let settlement = self.settlement.clone();
        let evaluate = move |input: &[u8], work: &Work| {
            settlement.confine(
                |_| ProducerDefect::Undeclared.into(),
                || {
                    let input = decode_admitted::<Q>(input, DecodeBudget::STORED).map_err(codec)?;
                    let output = run(&input, work).map_err(|stop| stop.0)?;
                    let column = encode_column(&output).map_err(codec)?;
                    Ok(RawBytes::try_new(column.into_vec()).map_err(codec)?)
                },
            )
        };
        if self
            .shared
            .insert(name, (decl, Arc::new(evaluate)))
            .is_some()
        {
            self.twice.get_or_insert(name);
        }
    }

    pub(super) fn shared_inputs(&self, inputs: &[SharedDecl]) -> Result<Evaluations, crate::Error> {
        inputs
            .iter()
            .map(|decl| {
                let name = decl.input.namespace();
                let binding = self
                    .shared
                    .get(name)
                    .filter(|(bound, _)| bound == decl)
                    .ok_or(crate::Error::RecipeBinding { recipe: name })?;
                Ok((name, binding.clone()))
            })
            .collect()
    }
}

impl super::Evaluation<'_, '_, '_> {
    pub(super) fn shared<Q: WorthShared>(&self, input: &Q) -> Engine<Q::Output> {
        let decl = SharedDecl::of::<Q>();
        let name = decl.input.namespace();
        let (_, run) = self
            .inputs
            .shared
            .get(name)
            .filter(|(bound, _)| *bound == decl)
            .ok_or(ProducerDefect::Undeclared)?;
        // Namespace, version and both layouts are bound at open. Frame
        // the namespace beside the full column, never a digest of it.
        let column = encode_column(input).map_err(codec)?;
        let mut key = worth_id::usize_to_u64(name.len()).to_le_bytes().to_vec();
        key.extend_from_slice(name.as_bytes());
        key.extend_from_slice(&decl.version.to_le_bytes());
        key.extend_from_slice(column.as_bytes());
        let key = RawBytes::try_new(key).map_err(codec)?;
        let answer = self
            .reads
            .borrow_mut()
            .shared(name, key, |work| run(column.as_bytes(), work))?;
        Ok(decode_admitted(answer.as_bytes(), DecodeBudget::STORED).map_err(codec)?)
    }
}
