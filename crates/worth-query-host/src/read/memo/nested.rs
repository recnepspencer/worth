//! What a found answer brings along. It is saved only if every answer it
//! demanded is saved already or in the same batch: its causes lead through
//! them, and a cold home then reruns only what an edit reached.
use std::collections::BTreeSet;
use std::sync::Arc;

use worth_query_decl::ProducerDecl;
use worth_relational::ReadingKey;

use super::persisted::Slot;
use super::{dependencies, previewed, publication::Pending, Error, MemoDisclosure, Pinned};
use crate::memo::stored::{producer, Demand};
use crate::memo::{Answers, Cached};

/// A child that has to be kept in memory, saved, or both.
pub(super) struct Nested {
    key: ReadingKey,
    cached: Arc<Cached>,
    /// Found where no published reading would look: to be kept in memory.
    adopted: bool,
    /// Where it is still to be saved.
    slot: Option<(Slot, ProducerDecl)>,
}

enum Found {
    /// Whoever saved it saved what it demanded too. Its value is let go of.
    Saved,
    Held(Nested),
}

/// What `cached`, found with the answers `from` of a preview, brings along.
/// `None` where it may not be saved in `slot`, since something it demanded is
/// kept nowhere or not named: only running it again finds that.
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
    let mut seen = BTreeSet::new();
    let mut nested: Vec<Nested> = Vec::new();
    let mut next = vec![cached.clone()];
    while let Some(answer) = next.pop() {
        let Some(demands) = answer.demands.named() else {
            return Ok(None);
        };
        for demand in demands {
            if !seen.insert(demand.identity) {
                continue;
            }
            match find(pinned, disclosure, demand, &from)? {
                None => return Ok(None),
                Some(Found::Saved) => {}
                Some(Found::Held(child)) => {
                    if child.slot.is_some() {
                        next.push(child.cached.clone());
                    }
                    nested.push(child);
                }
            }
        }
    }
    Ok(Some(nested))
}

/// The answer to `demand` here, wherever it is kept. The parent took in its
/// reads and witnesses, and they stand.
fn find(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    demand: &Demand,
    from: &Answers,
) -> Result<Option<Found>, Error> {
    let Some(decl) = producer(&pinned.core.program, demand.producer) else {
        return Ok(None);
    };
    let key = disclosure.key(demand.identity);
    let slot = Slot::of(*demand, disclosure.clone());
    let (cached, adopted) = if let Some(answer) = from.get(&key) {
        (Arc::new(answer.cached.at(disclosure.commit())), true)
    } else if let Some((cached, Some(_))) = dependencies::resident(pinned, disclosure, key)? {
        (cached, false)
    } else if slot.lookup(pinned, decl)?.is_some() {
        return Ok(Some(Found::Saved));
    } else if let Some(cached) = dependencies::fork(pinned, disclosure, (key, *demand))
        .or_else(|| Some(previewed::adopt(pinned, disclosure, key)?.0))
    {
        (Arc::new(cached), true)
    } else {
        return Ok(None);
    };
    let saved = slot.holds(pinned, decl, &cached)?;
    if saved && !adopted {
        return Ok(Some(Found::Saved));
    }
    Ok(Some(Found::Held(Nested {
        key,
        cached,
        adopted,
        slot: (!saved).then_some((slot, decl)),
    })))
}

/// Leaves `nested` to `pending` as if each had been demanded here. `false`
/// where one still to be saved found no room to wait for its release, so
/// nothing that demanded it may be saved either.
pub(super) fn stage(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    nested: Vec<Nested>,
    deferred: bool,
    pending: &mut Pending,
) -> Result<bool, Error> {
    for child in nested {
        let (key, cached) = (child.key, child.cached);
        let held = (child.adopted || deferred)
            && pending.reserve(pinned, key, &cached, &mut Default::default())?;
        if child.adopted && held {
            pending.resident.insert(key, cached.clone());
        }
        if let Some((slot, decl)) = child.slot {
            if deferred && !held {
                return Ok(false);
            }
            pending.saves.stage(slot, decl, disclosure, cached);
        }
    }
    Ok(true)
}
