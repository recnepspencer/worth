use crate::{live::Slot, server::Caller, WorthHttpServer};
use worth_query_decl::WorthProgram;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Via {
    Events,
    Socket,
}

pub(super) enum Mode {
    Http,
    Live(Caller, Via),
    /// A stream keeps its caller until the last byte has left.
    Closing(Option<(Caller, Via)>),
}

impl Mode {
    pub fn caller(&self) -> Option<&Caller> {
        match self {
            Self::Live(caller, _) | Self::Closing(Some((caller, _))) => Some(caller),
            Self::Http | Self::Closing(None) => None,
        }
    }

    pub fn authorized<P: WorthProgram>(
        &self,
        server: &WorthHttpServer<P>,
        stream: Option<&Slot>,
        now: i64,
    ) -> bool {
        self.caller()
            .is_none_or(|caller| server.check_standing(caller).is_ok())
            && stream.is_none_or(|slot| slot.authorized(now))
    }
}
