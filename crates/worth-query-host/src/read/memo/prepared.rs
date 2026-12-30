//! A probe runs the ordinary validated hit path. A miss releases its
//! flight immediately, so abandoning a batch cannot strand another reader.
use super::{Call, Confined, Error, PinnedSnapshot, Reading};
use std::sync::Arc;
use worth_exec::Work;
use worth_query_decl::{decode_atomic, Declares, Producer, WorthProducer};

impl<P> PinnedSnapshot<P> {
    /// Reuse an immutable typed output for the lifetime of its validated
    /// resident admission. Share `outputs` across pins. Only the first
    /// reader of an encoded hit decodes it.
    #[inline]
    pub fn produce_shared<W: WorthProducer<Output: Send + Sync>>(
        &self,
        outputs: &crate::SharedOutputs<W::Output>,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, Error>,
    ) -> Result<Arc<W::Output>, Error>
    where
        P: Declares<Producer, W>,
    {
        self.pinned()?;
        self.inner
            .produce_memo::<W, _, _>(
                reading,
                Some(|inner: super::ConfinedCore<'_>| produce(&Confined::new(inner))),
                &mut Call::default(),
                |c| {
                    c.identity
                        .resolve(outputs, (*c.demand.binding.as_bytes(), c.from), || {
                            Ok(decode_atomic(&c.value)?)
                        })
                },
                Arc::new,
            )?
            .ok_or_else(|| worth_relational::Error::Corrupt("missing memo computation").into())
    }
}

/// Hits and outstanding demands confined to this parent and pin.
#[must_use]
pub struct PreparedOrdered<'a, 'd, P, W: WorthProducer, T> {
    parent: &'a Confined<'a, P>,
    hits: Vec<Option<W::Output>>,
    missing: Vec<(usize, Reading<'d>, &'d T)>,
}

impl<'a, P> Confined<'a, P> {
    /// Resolve reusable children without running a callback on a miss.
    /// Hit status is scheduling information only and must not affect the
    /// producer's answer. Hits contribute their evidence immediately.
    #[inline]
    pub fn prepare_ordered<'d, W: WorthProducer, T>(
        &'a self,
        demands: &'d [T],
        reading: impl Fn(&'d T) -> Reading<'d>,
    ) -> Result<PreparedOrdered<'a, 'd, P, W, T>, Error>
    where
        P: Declares<Producer, W>,
    {
        let (hits, missing) = self.inner.prepare_ordered::<W, T>(demands, &reading)?;
        Ok(PreparedOrdered {
            parent: self,
            hits,
            missing,
        })
    }
}

type Prepared<'d, O, T> = (Vec<Option<O>>, Vec<(usize, Reading<'d>, &'d T)>);

impl super::ConfinedCore<'_> {
    fn prepared_hit<W: WorthProducer>(
        &self,
        reading: Reading<'_>,
    ) -> Result<Option<W::Output>, Error> {
        if self.call.suspended.replace(true) {
            return Err(Error::CyclicProducerDependency);
        }
        let mut call = Call {
            inherited: self.call.descend(),
            ..Call::default()
        };
        let absent = None::<fn(super::ConfinedCore<'_>) -> Result<W::Output, Error>>;
        let hit = self.root.produce_memo::<W, _, _>(
            reading,
            absent,
            &mut call,
            |c| Ok(decode_atomic(&c.value)?),
            std::convert::identity,
        );
        self.call.suspended.set(false);
        if hit.is_err() {
            self.call.evidence.borrow_mut().incomplete = true;
        }
        let hit = hit?;
        if hit.is_some() {
            let evidence = call
                .evidence
                .into_inner()
                .demanded(W::PRODUCER, reading.output);
            self.call
                .evidence
                .borrow_mut()
                .merge(&self.root.pinned, evidence);
        }
        Ok(hit)
    }

    fn prepare_ordered<'d, W: WorthProducer, T>(
        &self,
        demands: &'d [T],
        reading: &dyn Fn(&'d T) -> Reading<'d>,
    ) -> Result<Prepared<'d, W::Output, T>, Error> {
        self.call.read(|| {
            let mut hits = Vec::with_capacity(demands.len());
            let mut missing = Vec::new();
            for (i, item) in demands.iter().enumerate() {
                let reading = reading(item);
                let hit = self.prepared_hit::<W>(reading)?;
                if hit.is_none() {
                    missing.push((i, reading, item));
                }
                hits.push(hit);
            }
            Ok((hits, missing))
        })
    }
}

impl<P, W: WorthProducer<Output: Send>, T: Sync> PreparedOrdered<'_, '_, P, W, T>
where
    P: Declares<Producer, W>,
{
    /// One slot per original demand.
    pub fn hits(&self) -> &[Option<W::Output>] {
        &self.hits
    }
    /// The missing positions and their original inputs, in demand order.
    pub fn missing(&self) -> impl Iterator<Item = (usize, &T)> {
        self.missing.iter().map(|&(i, _, item)| (i, item))
    }
    /// Complete just the missing demands through the ordered worker and
    /// publication protocol. Another reader may have filled a slot since.
    pub fn complete_ordered(
        self,
        work: &Work,
        produce: impl Fn(&Confined<'_, P>, &Work, &T) -> Result<W::Output, Error> + Sync,
    ) -> Result<Vec<W::Output>, Error> {
        let answers = self.parent.produce_ordered::<W, _>(
            work,
            &self.missing,
            |m| m.1,
            |r, w, m| produce(r, w, m.2),
        )?;
        let mut next = answers.into_iter();
        self.hits
            .into_iter()
            .map(|v| {
                v.or_else(|| next.next()).ok_or_else(|| {
                    worth_relational::Error::Corrupt("missing ordered answer").into()
                })
            })
            .collect()
    }
}
