//! Rows outside every branch, through a session: keyed records and home
//! entities, read here and written by an action. A home row is durable and
//! never forks or rewinds. Either is read with `Read` on the session's
//! branch itself; a key naming an entity also needs that entity visible to
//! the session. A sensitive field is withheld from a reader without
//! `ReadSensitive` there, whether it is set or not. Each read is decided,
//! read and released through one view, from the root it was opened on.

use worth_authz::{Ability, RowShape};
use worth_home::ReleaseFence;
use worth_id::EntityId;
use worth_query_decl::lowering::{Declares, Entity, Record, WorthEntity, WorthRecord};
use worth_query_decl::{lowering::RecordAccess, EntityRef};
use worth_value::Value;

use super::Session;
use crate::disclose::{DisclosedEntity, Slots};
use crate::home::{program_space, Fenced};
use crate::Error;
use worth_query_settle::HomeLayout;

impl<P> Session<P> {
    /// The keyed record of `R` under `key`, as the session observes it.
    /// [`Error::AccessDenied`] for an [owned](RecordAccess::Owned) record,
    /// before anything is read: only an action declaring it reads one.
    #[inline]
    pub fn record<R: WorthRecord>(&self, key: &R::Key) -> Result<Option<DisclosedEntity<R>>, Error>
    where
        P: Declares<Record, R>,
    {
        let encoded = R::encode_record_key(key)?;
        self.inner.record::<R>(&encoded)
    }

    /// Whether `digest` is spent in nonce space `space`, as of the home's
    /// latest commit; an action spends one with
    /// [`Draft::spend_nonce`](crate::Draft::spend_nonce).
    #[inline]
    pub fn is_nonce_spent(&self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        self.inner.is_nonce_spent(space, digest)
    }

    /// Home entity `id` as the session observes it; [`Error::NotFound`]
    /// when it does not exist.
    #[inline]
    pub fn home_row<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<DisclosedEntity<E>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.home_row::<E>(id)
    }
}

impl crate::session::SessionCore {
    fn record<R: WorthRecord>(&self, key: &[Value]) -> Result<Option<DisclosedEntity<R>>, Error> {
        if R::RECORD.access() == RecordAccess::Owned {
            return Err(Error::AccessDenied {
                record: R::ROW_NAME,
            });
        }
        let home = self.core.lowered.home(R::ROW_NAME)?;
        let bytes = home.key_bytes(key)?;
        let opened = self.admit_home()?;
        let fence = ReleaseFence::Views(&[&opened.view]);
        self.core.release_after(fence, None, || {
            require_keys(&opened, key)?;
            let space = program_space(home);
            let Some(row) = opened.view.keyed_record(&space, &bytes)? else {
                return Ok(None);
            };
            let slots = disclose_home(&opened, home, &row)?;
            Ok(Some(DisclosedEntity::new(
                EntityId::new(home.table(), 0, 0),
                slots,
            )))
        })
    }

    fn is_nonce_spent(&self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        let opened = self.admit_home()?;
        let fence = ReleaseFence::Views(&[&opened.view]);
        self.core.release_after(fence, None, || {
            Ok(opened.view.program_nonce_spent(space, digest)?)
        })
    }

    fn home_row<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<DisclosedEntity<E>, Error> {
        let home = self.core.lowered.home(E::ROW_NAME)?;
        let opened = self.admit_home()?;
        let fence = ReleaseFence::Views(&[&opened.view]);
        self.core.release_after(fence, None, || {
            let row = (opened.view.home_record(id.id())?).ok_or(Error::NotFound(id.id()))?;
            Ok(DisclosedEntity::new(
                id.id(),
                disclose_home(&opened, home, &row)?,
            ))
        })
    }

    /// The session's view of its branch, refused unless it may read the
    /// branch's home rows there.
    fn admit_home(&self) -> Result<Fenced, Error> {
        self.core.require_open()?;
        let opened = self.core.open_view(self.branch()?, self.reader(), None)?;
        opened.require(Ability::Read)?;
        Ok(opened)
    }
}

/// Refuses a key naming an entity the session may not see.
fn require_keys(opened: &Fenced, key: &[Value]) -> Result<(), Error> {
    for entity in key.iter().filter_map(|value| match value {
        Value::Entity(entity) => Some(*entity),
        Value::Bool(_)
        | Value::Int(_)
        | Value::UInt(_)
        | Value::Float(_)
        | Value::Decimal(_)
        | Value::BigInt(_)
        | Value::Text(_)
        | Value::Bytes(_)
        | Value::Date(_)
        | Value::Timestamp(_)
        | Value::Name(_)
        | Value::Blob(_)
        | Value::Secret(_)
        | Value::Stamp(_) => None,
    }) {
        if !opened.view.exists(entity)? {
            return Err(Error::NotFound(entity));
        }
    }
    Ok(())
}

/// `row` of `home` as the session may observe it. A home record is home
/// metadata read by a session that may enter its branch, not a branch
/// row: no row grant reaches it, so the rights the session holds on its
/// branch decide each field as its policy asks, through the one
/// disclosure of a branch record. A sealed secret is withheld from a
/// session that may not reveal it, so sealed and unset look alike, and
/// discloses as its envelope to one that may; never as plaintext.
fn disclose_home(opened: &Fenced, home: &HomeLayout, row: &[Value]) -> Result<Slots, Error> {
    let policies = home.fields().iter().map(|field| field.shape().policy());
    let disclosure = opened.branch_disclosure(&RowShape::new(policies.clone()))?;
    let slots = policies.zip(home.decode(row)).enumerate();
    slots
        .map(|(at, (policy, slot))| Ok(disclosure.optional_field(at, policy, slot.as_ref())?))
        .collect()
}

impl<P, const WRITE: bool> crate::GovernanceTx<'_, P, WRITE> {
    /// Check the viewer on this governance snapshot, including its exact
    /// open Home and the purpose under which it requests disclosure.
    pub fn viewer_can_read(
        &mut self,
        viewer: &crate::Session<P>,
        branch: crate::BranchId,
    ) -> Result<bool, Error> {
        if !std::sync::Arc::ptr_eq(self.core, &viewer.inner.core) {
            return Ok(false);
        }
        let actor = viewer.reader().on(branch, self.now()?);
        for right in [
            worth_query_decl::Ability::Enter,
            worth_query_decl::Ability::Read,
        ] {
            if let Err(error) = self.tx.require_branch_access(actor, branch, right) {
                let error = Error::from(error);
                if matches!(
                    error.kind(),
                    crate::RefusalKind::Authz | crate::RefusalKind::NotFound
                ) {
                    return Ok(false);
                }
                return Err(error);
            }
        }
        Ok(true)
    }
}
