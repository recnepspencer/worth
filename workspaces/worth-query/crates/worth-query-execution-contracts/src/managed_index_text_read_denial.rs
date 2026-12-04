use crate::managed_index_denial::WorthQueryManagedIndexStop as Stop;
use crate::projection_denial::WorthQueryApplicationProjectionDenial;

/// A controlled read refused either its actual projection or original request.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryManagedIndexTextReadDenial {
    Projection(WorthQueryApplicationProjectionDenial),
    Controlled(Stop),
}

impl From<Stop> for WorthQueryManagedIndexTextReadDenial {
    fn from(cause: Stop) -> Self {
        Self::Controlled(cause)
    }
}
impl From<WorthQueryApplicationProjectionDenial> for WorthQueryManagedIndexTextReadDenial {
    fn from(cause: WorthQueryApplicationProjectionDenial) -> Self {
        Self::Projection(cause)
    }
}

impl std::fmt::Display for WorthQueryManagedIndexTextReadDenial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("managed Source text read denied")
    }
}
impl std::error::Error for WorthQueryManagedIndexTextReadDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Projection(cause) => Some(cause),
            Self::Controlled(cause) => Some(cause),
        }
    }
}
