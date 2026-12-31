#[derive(Clone, Copy, PartialEq, Eq, worth_macros::WorthAbilities)]
#[worth(name = "acme.abilities")]
pub enum Acme<T> {
    Publish,
    Unused(std::marker::PhantomData<T>),
}

fn main() {}
