//! Only the governed read side of a restored Home is reachable.
use super::{Core, Home};
use crate::{Error, HomeId, PrefixReport, RecoveryPoint};
use std::{marker::PhantomData, sync::Arc};

/// Source facts at the selected point and the newly published destination.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RestoreReport {
    pub prefix: PrefixReport,
    pub destination: HomeId,
    pub destination_epoch: u32,
    pub release: [u8; 32],
}

impl RestoreReport {
    pub fn point(&self) -> RecoveryPoint {
        self.prefix.point
    }
}

/// An immutable child. No session, handler registry, secret or driver capability.
pub struct IsolatedHome<P> {
    pub(crate) home: Home<P>,
    point: RecoveryPoint,
}

impl<P> IsolatedHome<P> {
    pub(crate) fn new(core: Arc<Core>, point: RecoveryPoint) -> Self {
        Self {
            point,
            home: Home {
                core,
                schedules: Arc::default(),
                program: PhantomData,
            },
        }
    }

    pub fn point(&self) -> RecoveryPoint {
        self.point
    }

    pub fn close(self) -> Result<(), Error> {
        self.home.close()
    }
}
