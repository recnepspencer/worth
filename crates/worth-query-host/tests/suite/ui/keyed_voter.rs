use worth_query_decl::{Declares, WorthAction};
use worth_query_host::{Acted, Error, Run, RunKey, Session};

fn post<P: Declares<A>, A: WorthAction>(s: &Session<P>) -> Result<Acted<()>, Error> {
    let run = Run::Keyed { key: RunKey::unbounded([1; 32]), request: [2; 32] };
    s.act::<A, _>(run, s.principal(), None, |_| Ok(()))
}
fn main() {}
