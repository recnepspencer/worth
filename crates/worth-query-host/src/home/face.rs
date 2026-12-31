//! A home held by its program's public face, used as the program behind it.
//! Both are one open home: only what its handle may name differs.
use worth_query_decl::{lowering::Behind, lowering::FaceOf, WorthProgram};

use super::Home;
use crate::{Error, IsolatedHome};

impl<P: WorthProgram> Home<P> {
    /// This open home as `Q`, the program `P` is the public face of. Only
    /// the crate declaring the face can say which program that is, and
    /// only one able to name `Q` can ask. Refused unless this home's
    /// program installs everything `Q` declares.
    #[inline]
    pub fn behind<Q: WorthProgram>(&self) -> Result<Home<Q>, Error>
    where
        P: FaceOf<Behind<Q>>,
    {
        self.core.program.installs::<Q>()?;
        Ok(Home::from_core(self.core.clone(), self.schedules.clone()))
    }
}

impl<P: WorthProgram> IsolatedHome<P> {
    /// This snapshot as `Q`, as [`Home::behind`] does for an open home.
    pub fn behind<Q: WorthProgram>(&self) -> Result<IsolatedHome<Q>, Error>
    where
        P: FaceOf<Behind<Q>>,
    {
        let home = self.home.behind()?;
        Ok(IsolatedHome { home })
    }
}
