//! Declared producers memoized over one pinned snapshot (Tier 2): an
//! output is reused only by a reader whose view discloses exactly what the
//! producer's did, under the producer's declared reproducibility, and an
//! observational producer runs afresh unless it declares otherwise.

use worth_query_decl::{
    decode_atomic, encode_atomic, Evaluation, ProducerDecl, Reproducibility, WorthProducer,
};
use worth_relational::{MemoRequest, MemoTag};
use worth_value::Value;

use super::PinnedSnapshot;
use crate::disclose::Pinned;
use crate::Error;

impl<P> PinnedSnapshot<P> {
    /// Answers producer `W` for `inputs` (and `seed`, when it is seeded)
    /// from an entry bound to this snapshot's disclosure, or runs
    /// `produce` over this snapshot and records its output.
    pub fn memoized<W: WorthProducer>(
        &self,
        (inputs, seed): (&[u8], u64),
        produce: impl FnOnce(&Self) -> Result<W::Output, Error>,
    ) -> Result<(W::Output, MemoTag), Error> {
        let mut produce = Some(produce);
        let mut run = || {
            let run = produce.take().ok_or(Error::Relational(Box::new(
                worth_relational::Error::Poisoned,
            )))?;
            Ok(encode_atomic(&run(self)?)?)
        };
        let (value, tag) = memo(self.pinned(), W::PRODUCER, (inputs, seed), &mut run)?;
        Ok((decode_atomic(&value)?, tag))
    }
}

/// Answers producer `decl` from the memo bound to `pinned`'s disclosure,
/// or runs `run` once and records its encoded output.
fn memo(
    pinned: &Pinned,
    decl: ProducerDecl,
    (inputs, seed): (&[u8], u64),
    run: &mut dyn FnMut() -> Result<Value, Error>,
) -> Result<(Value, MemoTag), Error> {
    if decl.evaluation() != Evaluation::Fresh {
        return Err(Error::unsupported(
            decl.name(),
            "only a fresh producer reaches the tier-two memo",
        ));
    }
    let mut refused = None;
    let answered = pinned
        .core
        .rel
        .memoized(&pinned.view, request(decl, inputs, seed), |_| {
            run().map(|output| vec![output]).map_err(|error| {
                refused = Some(error);
                worth_relational::Error::Producer(decl.name().to_owned())
            })
        });
    if let Some(error) = refused {
        return Err(error);
    }
    let (output, tag) = answered?;
    match <[Value; 1]>::try_from(output) {
        Ok([value]) => Ok((value, tag)),
        Err(_) => Err(Error::unsupported(
            decl.name(),
            "a memo entry holds one output",
        )),
    }
}

/// The relational request for producer `decl` over `inputs`.
fn request(decl: ProducerDecl, inputs: &[u8], seed: u64) -> MemoRequest {
    let mut recipe = blake3::Hasher::new_derive_key("worth.host.producer.v1");
    recipe.update(decl.name().as_bytes());
    recipe.update(&decl.version().to_le_bytes());
    let output = decl.output();
    recipe.update(output.namespace().as_bytes());
    recipe.update(&output.version().to_le_bytes());
    recipe.update(&output.schema_digest().to_le_bytes());
    let recipe = u64::from_le_bytes(recipe.finalize().as_bytes()[..8].try_into().expect("8"));
    let reproducibility = match decl.reproducibility_posture() {
        Reproducibility::Exact => worth_relational::Reproducibility::Exact,
        Reproducibility::Seeded => worth_relational::Reproducibility::Seeded(seed),
        Reproducibility::Observational => worth_relational::Reproducibility::Observational,
    };
    let inputs = *blake3::hash(inputs).as_bytes();
    MemoRequest::new(recipe, inputs, reproducibility)
        .require_fresh_occurrence(decl.requires_fresh_occurrence())
}
