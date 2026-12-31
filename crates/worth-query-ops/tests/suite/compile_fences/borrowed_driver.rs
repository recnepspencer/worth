use worth_query_decl::WorthProgram;
use worth_query_host::Home;
use worth_query_ops::{EffectDriver, HomeWorkerBuilder};

fn escape<P: WorthProgram>(home: &Home<P>, provider: &dyn EffectDriver) {
    let _ = HomeWorkerBuilder::new(home).fallback(provider).spawn();
}

fn main() {}
