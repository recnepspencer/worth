//! What an application may name of the identity home: its program lists the
//! watermark and the query App Homes follow it by, and nothing else.

use worth_net::WorthNetClient;
use worth_query_decl::{Entity, Listing, Query, WorthProgram};
use worth_query_host::{Home, HomeConfig, RamDisk, RamMedia};
use worth_sso::{watermark_stream, Error, Identity, IdentityHome, KeyCustody};
use worth_sso::{RevocationWatermark, Watermark};

trait Public {}
impl Public for () {}
impl Public for Listing<Entity, Watermark> {}
impl Public for Listing<Query, RevocationWatermark> {}
impl<A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P> Public
    for (A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P)
where
    A: Public, B: Public, C: Public, D: Public, E: Public, F: Public, G: Public, H: Public,
    I: Public, J: Public, K: Public, L: Public, M: Public, N: Public, O: Public, P: Public,
{
}

fn lists_only_public_types<P: WorthProgram<Declared: Public>>() {}

fn follow(client: &mut WorthNetClient<Identity>) -> Result<(), worth_net::Error> {
    client.subscribe(watermark_stream(), None)
}

fn open(config: HomeConfig, custody: KeyCustody) -> Result<IdentityHome, Error> {
    let (home, _) = Home::<Identity>::open(RamMedia::new(&RamDisk::new()), config)?;
    IdentityHome::open(home, custody)
}

fn main() {
    lists_only_public_types::<Identity>();
    let _ = (follow, open);
}
