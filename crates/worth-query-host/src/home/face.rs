//! A home held by its program's public face, used as the program behind it.
use worth_query_decl::{
    lowering::{Behind, FaceOf, ProgramScope},
    WorthProgram,
};

use super::Home;
use crate::Error;

impl<P: WorthProgram> Home<P> {
    /// This open home as `Q`, the program `P` is the public face of.
    #[inline]
    pub fn behind<Q: WorthProgram>(&self) -> Result<Home<Q>, Error>
    where
        P: FaceOf<Behind<Q>> + ProgramScope<Resources = Q::Resources>,
    {
        self.core.program.installs::<Q>()?;
        Ok(Home::from_core(
            self.core.clone(),
            self.schedules.clone(),
            self.resources.clone(),
        ))
    }
}
