//! What a found answer brings along. One that is saved saves every answer it
//! demanded too: its causes lead through them, and a cold home then reruns
//! only what an edit reached.
use std::collections::BTreeSet;
use std::sync::Arc;

use worth_query_decl::ProducerDecl;
use worth_relational::ReadingKey;

use super::persisted::Slot;
use super::{dependencies, previewed, publication::Pending, Error, MemoDisclosure, Pinned};
use crate::memo::stored::{producer, Demand, Input};
use crate::memo::{Answers, Cached};

pub(super) struct Nested {
    key: ReadingKey,
    cached: Arc<Cached>,
    /// Found where no published reading would look: to be kept in memory.
    adopted: bool,
    /// Where it is still to be saved.
    slot: Option<(Slot, ProducerDecl)>,
}

/// What `cached`, found with the answers `from` of a preview, brings along.
/// `None` where saving it in `slot` would cut its causes short, since one
/// they lead through is kept nowhere: only running it again finds that one.
pub(super) fn below(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    (slot, decl): (Option<&Slot>, ProducerDecl),
    cached: &Arc<Cached>,
    from: Answers,
) -> Result<Option<Vec<Nested>>, Error> {
    let slot = slot.filter(|_| !disclosure.fenced_by_another());
    if slot.map_or(Ok(true), |slot| slot.holds(pinned, decl, cached))? {
        let kept = from.into_iter().map(|(key, answer)| Nested {
            key,
            cached: Arc::new(answer.cached.at(disclosure.commit())),
            adopted: true,
            slot: None,
        });
        return Ok(Some(kept.collect()));
    }
    let (mut led_to, mut found) = (BTreeSet::new(), BTreeSet::new());
    let mut seen = BTreeSet::new();
    let mut nested: Vec<Nested> = Vec::new();
    let mut next = vec![cached.clone()];
    while let Some(answer) = next.pop() {
        led_to.extend(children(&answer));
        for demand in answer.demands.iter() {
            if !seen.insert(demand.identity) {
                continue;
            }
            let Some(child) = find(pinned, disclosure, demand, &from)? else {
                continue;
            };
            found.extend(demand.output);
            match &child.slot {
                Some(_) => next.push(child.cached.clone()),
                // Whoever saved it saved what its causes lead through.
                None => found.extend(children(&child.cached)),
            }
            nested.push(child);
        }
    }
    Ok(led_to.is_subset(&found).then_some(nested))
}

fn children(cached: &Cached) -> impl Iterator<Item = (worth_id::EntityId, usize)> + '_ {
    cached.inputs.iter().filter_map(|input| match *input {
        Input::Child(id, index) => Some((id, index)),
        Input::Row(_) | Input::Aspect(..) => None,
    })
}

/// The answer to `demand` here, wherever it is kept. The parent took in its
/// reads and witnesses, and they stand.
fn find(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    demand: &Demand,
    from: &Answers,
) -> Result<Option<Nested>, Error> {
    let Some(decl) = producer(&pinned.core.program, demand.producer) else {
        return Ok(None);
    };
    let key = disclosure.key(demand.identity);
    let slot = Slot::of(*demand, disclosure.clone());
    let (cached, adopted) = if let Some(answer) = from.get(&key) {
        (Arc::new(answer.cached.at(disclosure.commit())), true)
    } else if let Some((cached, Some(_))) = dependencies::resident(pinned, disclosure, key)? {
        (cached, false)
    } else if let Some(cached) = slot.lookup(pinned, decl)? {
        (Arc::new(cached), false)
    } else if let Some(cached) = dependencies::fork(pinned, disclosure, (key, *demand))
        .or_else(|| Some(previewed::adopt(pinned, disclosure, key)?.0))
    {
        (Arc::new(cached), true)
    } else {
        return Ok(None);
    };
    let saved = slot.holds(pinned, decl, &cached)?;
    Ok(Some(Nested {
        key,
        cached,
        adopted,
        slot: (!saved).then_some((slot, decl)),
    }))
}

/// Leaves `nested` to `pending` as if each had been demanded here.
pub(super) fn stage(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    nested: Vec<Nested>,
    deferred: bool,
    pending: &mut Pending,
) -> Result<(), Error> {
    for child in nested {
        let (key, cached) = (child.key, child.cached);
        let held = (child.adopted || deferred && child.slot.is_some())
            && pending.reserve(pinned, key, &cached, &mut Default::default())?;
        if child.adopted && held {
            pending.resident.insert(key, cached.clone());
        }
        if let Some((slot, decl)) = child.slot
            && (held || !deferred)
        {
            pending.saves.stage(slot, decl, disclosure, cached);
        }
    }
    Ok(())
}
