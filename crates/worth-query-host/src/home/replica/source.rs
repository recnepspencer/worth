//! One export cursor per open, independent of read capacity. Disconnect
//! drops placement. Eviction, reset and reopen also lose the evidence
//! for extending a history.
use super::{read::Route, ReplicaBinding, ReplicaPoint, ReplicaSource};
use crate::Error;
use std::sync::{Arc, Weak};
use worth_query_decl::EntityId;
use worth_store::{ExportCursor, ReplicaResume};

#[derive(Default)]
pub(crate) struct Routes {
    pub(crate) connection: Weak<Route>,
    generation: u64,
    cursor: Option<ExportCursor>,
    busy: bool,
}

impl Routes {
    pub(super) fn active(&self, route: &Arc<Route>) -> bool {
        self.connection.ptr_eq(&Arc::downgrade(route))
    }

    fn advance(&mut self) -> Result<(), Error> {
        self.generation = self
            .generation
            .checked_add(1)
            .ok_or(worth_store::Error::ReplicaRole)?;
        if let Some(route) = self.connection.upgrade() {
            route.clear()?;
        }
        self.busy = false;
        Ok(())
    }

    pub(super) fn replace(
        &mut self,
        route: &Arc<Route>,
        binding: ReplicaBinding,
    ) -> Result<(), Error> {
        self.advance()?;
        self.cursor = self.cursor.take().filter(|c| c.binding() == binding);
        self.connection = Arc::downgrade(route);
        Ok(())
    }

    pub(super) fn reset(&mut self) -> Result<(), Error> {
        self.advance()?;
        self.cursor = None;
        Ok(())
    }

    /// Confirms a whole point, or continues the offer whose prefix the
    /// receiver holds from its next part. A base this source no longer
    /// offers restarts; an extension it cannot continue retires the replica.
    pub(super) fn confirm(
        &mut self,
        binding: ReplicaBinding,
        resume: ReplicaResume,
        expected: Option<ReplicaPoint>,
    ) -> Result<(), Error> {
        let point = resume.point;
        let held = resume.held;
        let resumed = self
            .cursor
            .as_mut()
            .filter(|c| c.binding() == binding)
            .filter(|c| expected.is_none_or(|p| p == point && c.offered() == Some(point)))
            .is_some_and(|c| c.resume_with(&resume).is_ok());
        if resumed {
            return Ok(());
        }
        self.reset()?;
        if held.is_some_and(|h| h.base) {
            return Ok(());
        }
        Err(worth_store::Error::OutsideCoverage.into())
    }

    pub(super) fn delegates(&self, point: ReplicaPoint) -> bool {
        self.cursor.as_ref().is_some_and(|cursor| {
            cursor.acknowledged() == Some(point) && cursor.offered().is_none()
        })
    }
}

type Packet = Option<(ReplicaPoint, Vec<u8>)>;

impl<P> ReplicaSource<'_, P> {
    pub fn next(&self, principal: EntityId, resume: &[u8]) -> Result<Packet, Error> {
        self.offer(principal, resume, None)
    }

    pub(super) fn offer(
        &self,
        principal: EntityId,
        resume: &[u8],
        via: Option<&Arc<Route>>,
    ) -> Result<Packet, Error> {
        self.authorize(principal)?;
        let point = self.resume(resume)?;
        let core = &self.home.core;
        let (generation, before) = {
            let mut routes = core.replica.lock()?;
            if let Some(route) = via {
                if !routes.active(route) {
                    return Err(Error::from(worth_store::Error::ReplicaRole));
                }
            } else if point.is_some() && routes.connection.upgrade().is_some() {
                return Err(Error::from(worth_store::Error::ReplicaRole));
            }
            if let Some(point) = point {
                routes.confirm(self.binding, point, None)?;
                if routes.busy {
                    return Ok(None);
                }
            } else {
                // A reset supersedes even an in-flight offer. Its generation
                // can no longer publish a packet or restore old placement.
                routes.reset()?;
                if via.is_none() {
                    routes.connection = Weak::new();
                }
            }
            routes.busy = true;
            (routes.generation, routes.cursor.clone())
        };

        let result = self.prepare(before.clone()).and_then(|offer| {
            self.authorize(principal)?;
            Ok(offer)
        });
        let mut routes = core.replica.lock()?;
        if routes.generation != generation {
            return Err(Error::from(worth_store::Error::ReplicaRole));
        }
        routes.busy = false;
        if routes.cursor != before || via.is_some_and(|route| !routes.active(route)) {
            return Err(Error::from(worth_store::Error::ReplicaRole));
        }
        if matches!(
            result,
            Err(Error::Store(ref error)) if **error == worth_store::Error::OutsideCoverage
        ) {
            routes.reset()?;
        }
        let (cursor, packet) = result?;
        if cursor.binding() != self.binding {
            return Err(Error::from(worth_store::Error::ReplicaRole));
        }
        routes.cursor = Some(cursor);
        Ok(packet)
    }

    fn prepare(&self, cursor: Option<ExportCursor>) -> Result<(ExportCursor, Packet), Error> {
        let home = &self.home.core.rel;
        let (cursor, transfer) = match cursor {
            Some(mut cursor) => {
                // A base sent in parts continues until the receiver confirms it.
                let next = match cursor.acknowledged() {
                    None => cursor.next_base_part()?,
                    Some(_) => home.replica_extension(&mut cursor)?,
                };
                let Some(transfer) = next else {
                    return Ok((cursor, None));
                };
                (cursor, transfer)
            }
            None => home.replica_base(self.binding, self.site.deployment)?,
        };
        let point = transfer.point();
        let token = self.token(point, transfer.completes());
        let bytes = transfer.into_bytes();
        let tag = self.site.import_tag(self.channel(), token, &bytes);
        Ok((
            cursor,
            Some((point, [token.as_slice(), &tag, &bytes].concat())),
        ))
    }
}
