//! One source slot per open. Disconnect drops placement, while eviction,
//! reset and reopen also lose the evidence for extending a history.
use super::{read::Route, PrincipalId, ReplicaBinding, ReplicaPoint, ReplicaSource};
use crate::Error;
use std::sync::{Arc, Weak};
use worth_store::ExportCursor;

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
        self.generation = self.generation.checked_add(1).ok_or(Error::ReplicaRole)?;
        self.busy = false;
        Ok(())
    }

    pub(super) fn replace(
        &mut self,
        route: &Arc<Route>,
        binding: ReplicaBinding,
    ) -> Result<(), Error> {
        self.advance()?;
        self.cursor = self.cursor.filter(|cursor| cursor.binding() == binding);
        self.connection = Arc::downgrade(route);
        Ok(())
    }

    pub(super) fn reset(&mut self) -> Result<(), Error> {
        self.advance()?;
        self.cursor = None;
        Ok(())
    }

    pub(super) fn confirm(
        &mut self,
        binding: ReplicaBinding,
        point: ReplicaPoint,
        expected: Option<ReplicaPoint>,
    ) -> Result<(), Error> {
        let cursor = self
            .cursor
            .as_mut()
            .filter(|c| c.binding() == binding)
            .ok_or(Error::OutsideCoverage)?;
        if expected.is_some_and(|p| p != point || cursor.offered() != Some(point))
            || cursor.resume(point).is_err()
        {
            self.reset()?;
            return Err(Error::OutsideCoverage);
        }
        Ok(())
    }

    pub(super) fn delegates(&self, point: ReplicaPoint) -> bool {
        self.cursor.is_some_and(|cursor| {
            cursor.acknowledged() == Some(point) && cursor.offered().is_none()
        })
    }
}

type Packet = Option<(ReplicaPoint, Vec<u8>)>;

impl<P> ReplicaSource<'_, P> {
    pub fn next(&self, principal: PrincipalId, resume: &[u8]) -> Result<Packet, Error> {
        self.offer(principal, resume, None)
    }

    pub(super) fn offer(
        &self,
        principal: PrincipalId,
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
                    return Err(Error::ReplicaRole);
                }
            } else if point.is_some() && routes.connection.upgrade().is_some() {
                return Err(Error::ReplicaRole);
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
                if let Some(route) = via {
                    route.clear()?;
                } else {
                    routes.connection = Weak::new();
                }
            }
            routes.busy = true;
            (routes.generation, routes.cursor)
        };

        let result = self.prepare(before).and_then(|offer| {
            self.authorize(principal)?;
            Ok(offer)
        });
        let mut routes = core.replica.lock()?;
        if routes.generation != generation {
            return Err(Error::ReplicaRole);
        }
        routes.busy = false;
        if routes.cursor != before || via.is_some_and(|route| !routes.active(route)) {
            return Err(Error::ReplicaRole);
        }
        if matches!(result, Err(Error::OutsideCoverage)) {
            routes.reset()?;
        }
        let (cursor, packet) = result?;
        if cursor.binding() != self.binding {
            return Err(Error::ReplicaRole);
        }
        routes.cursor = Some(cursor);
        Ok(packet)
    }

    fn prepare(&self, cursor: Option<ExportCursor>) -> Result<(ExportCursor, Packet), Error> {
        let home = &self.home.core.rel;
        let (cursor, transfer) = if let Some(mut cursor) = cursor {
            let Some(transfer) = home.replica_extension(&mut cursor)? else {
                return Ok((cursor, None));
            };
            (cursor, transfer)
        } else {
            home.replica_base(self.binding, self.site.deployment)?
        };
        let point = transfer.point();
        let bytes = transfer.into_bytes();
        let token = self.token(point);
        let tag = self.site.import_tag(self.channel(), token, &bytes);
        Ok((
            cursor,
            Some((point, [token.as_slice(), &tag, &bytes].concat())),
        ))
    }
}
