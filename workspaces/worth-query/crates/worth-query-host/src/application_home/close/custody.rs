//! The same boxed close continuation travels through the public Host refusal.
use super::{CloseCustody, WorthQueryApplicationHome};

pub(super) trait HomeCloseCustodyBacking<Schema, Program>: Send {
    fn custody(&self) -> &CloseCustody<Schema, Program>;
    fn into_custody(self: Box<Self>) -> CloseCustody<Schema, Program>;
    fn resume(
        self: Box<Self>,
    ) -> Result<
        WorthQueryApplicationHome<Schema, Program>,
        Box<dyn HomeCloseCustodyBacking<Schema, Program>>,
    >;
}

impl<Schema: 'static, Program: 'static> HomeCloseCustodyBacking<Schema, Program>
    for CloseCustody<Schema, Program>
{
    fn custody(&self) -> &CloseCustody<Schema, Program> {
        self
    }

    fn into_custody(self: Box<Self>) -> CloseCustody<Schema, Program> {
        *self
    }

    fn resume(
        self: Box<Self>,
    ) -> Result<
        WorthQueryApplicationHome<Schema, Program>,
        Box<dyn HomeCloseCustodyBacking<Schema, Program>>,
    > {
        match *self {
            CloseCustody::WorldAdmission { home, .. }
            | CloseCustody::QueryAdmission { home, .. } => Ok(home),
            _ => Err(self),
        }
    }
}
