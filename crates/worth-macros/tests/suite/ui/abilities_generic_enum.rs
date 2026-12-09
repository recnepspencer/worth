#[derive(Clone, Copy, PartialEq, Eq, worth_macros::WorthAbilities)]
#[worth(abilities = "acme.abilities")]
#[repr(u8)]
pub enum Acme<T> {
    Publish = 0,
    Unused(std::marker::PhantomData<T>) = 1,
}

fn main() {}
