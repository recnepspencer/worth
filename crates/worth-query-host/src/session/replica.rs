use crate::{disclose::Slots, Error, FrontDoorOp, Session, Value};
use worth_authz::DisclosedOptional;
use worth_query_decl::{Declares, EntityRef, WorthEntity};

type Row = Option<Vec<Option<Option<Value>>>>;
fn decode(row: Row, width: usize) -> Option<Option<Slots>> {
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
    pub fn replicated_row<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<E::View, Error>
    where
        P: Declares<E>,
    {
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
    fn remote_slots(&self, id: crate::EntityId) -> Result<Option<Option<Slots>>, Error> {
        let core = &self.core;
        core.admit(FrontDoorOp::Read)?;
        let branch = self.branch()?;
        let actor = self.reader();
        let admitted = core.open_view(branch, actor, None)?;
        let routes = core.replica.lock()?.clone();
        for route in routes.iter().filter_map(std::sync::Weak::upgrade) {
            if route.current(core)
                && let Some((row, expiry)) = route.request(core, &admitted, id)
                && let Some(slots) = decode(row, core.lowered.layout(id.table())?.slots.len())
                && route.current(core)
                && self.branch()? == branch
                && core.releases(&admitted, actor, expiry)
            {
                core.released_rows
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return Ok(Some(slots));
            }
        }
        Ok(None)
    }
}
