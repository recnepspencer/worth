use crate::{disclose::Slots, Error, Session};
use worth_authz::DisclosedOptional;
use worth_home::ReleaseFence;
use worth_query_decl::lowering::{Declares, Entity, Value, WorthEntity};
use worth_query_decl::EntityRef;
use worth_value::Timestamp;

use crate::home::ReplicaRow;
fn decode(row: ReplicaRow, width: usize) -> Option<Option<Slots>> {
    let Some(row) = row else { return Some(None) };
    if row.len() != width {
        return None;
    }
    let mut slots = Vec::with_capacity(width);
    for field in row {
        let verdict = match field {
            None => DisclosedOptional::Absent,
            Some(None) => DisclosedOptional::Withheld,
            Some(Some(Value::Secret(_))) => return None,
            Some(Some(v)) => DisclosedOptional::Present(v),
        };
        slots.push(verdict.into_field());
    }
    Some(Some(slots))
}

impl<P> Session<P> {
    /// One disclosed view. Placement and progress are private to operators.
    #[inline]
    pub fn replicated_row<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<E::View, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.replicated_row::<E>(id)
    }
}

impl crate::session::SessionCore {
    fn replicated_row<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<E::View, Error> {
        // Secret summaries and reveal capabilities stay at the source.
        if E::FIELDS
            .iter()
            .any(|f| matches!(f.shape().policy(), worth_authz::FieldPolicy::Secret))
        {
            return self.pin()?.view(id);
        }
        if let Some(slots) = self.remote_slots(id.id())? {
            return Ok(E::view(&slots.ok_or(Error::NotFound(id.id()))?)?);
        }
        self.pin()?.view(id)
    }

    fn remote_slots(&self, id: worth_query_decl::EntityId) -> Result<Option<Option<Slots>>, Error> {
        let core = &self.core;
        core.require_open()?;
        let branch = self.branch()?;
        let actor = self.reader();
        let admitted = core.open_view(branch, actor, None)?;
        let route = core.replica.lock()?.connection.upgrade();
        let Some(route) = route else {
            return Ok(None);
        };
        let Some((row, expiry, point)) = route.request(core, &admitted, id) else {
            return Ok(None);
        };
        let Some(slots) = decode(row, core.lowered.layout(id.table())?.field_slots().len()) else {
            return Ok(None);
        };
        // A follower response is still private: released through the
        // admitted view before it expires, and only if the reader,
        // re-admitted with its authority once the release is judged, still
        // stands where it was admitted.
        let fence = ReleaseFence::Views(&[&admitted.view]);
        let expiry = Some(Timestamp::from_unix_micros(expiry));
        let stands = || -> Result<bool, Error> {
            core.require_open()?;
            let status = core.rel.principal_status(actor.principal())?;
            Ok(self.branch()? == branch
                && matches!(status, crate::PrincipalStatus::Active)
                && core.open_view(branch, actor, None)?.mark() == admitted.mark()
                && route.eligible(core, &admitted, point))
        };
        let released = core.release_after(fence, expiry, || Ok::<_, Error>(()));
        if released.is_err() || !stands().unwrap_or(false) {
            return Ok(None);
        }
        core.released_rows
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(Some(slots))
    }
}
