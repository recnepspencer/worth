//! An application cannot have the compiler find the program behind the
//! identity home's public one for it.

use worth_query_decl::{lowering::Behind, lowering::FaceOf, WorthProgram};
use worth_query_host::{Error, Home};
use worth_sso::Identity;

trait Reach<Q> {
    fn reach(&self) -> Result<(), Error>;
}

impl<Q: WorthProgram> Reach<Q> for Home<Identity>
where
    Identity: FaceOf<Behind<Q>>,
{
    fn reach(&self) -> Result<(), Error> {
        self.behind::<Q>().map(drop)
    }
}

fn open(home: &Home<Identity>) -> Result<(), Error> {
    home.reach()
}

fn main() {
    let _ = open;
}
