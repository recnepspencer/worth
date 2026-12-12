//! Run with cargo run -p worth-http --example sync_clients -- target/bank-clients
#![forbid(unsafe_code)]

use std::{io::Write, path::PathBuf, sync::Arc};
use worth_http::{
    ClientTarget, DescribableCodec, HttpAuthenticator, HttpLimits, JsonPage, QueryCodec,
    WorthHttpRouter, WorthHttpServer,
};
use worth_query_decl::{worth_program, BranchAuthorization, RebacPolicy, WorthQuery, WorthSchema};
use worth_query_host::{
    CursorKey, Home, HomeConfig, HomeId, ManualClock, RamDisk, RamMedia, Timestamp,
};

#[derive(WorthSchema)]
#[worth(entity = "bank.account")]
struct Account {
    active: bool,
}

#[derive(WorthQuery)]
#[worth(query="bank.accounts", from=Account, public, select(active), limit=20)]
struct Accounts;

worth_program! {
    struct Bank;
    name:"bank", entities:[Account], actions:[], queries:[Accounts],
    authorization:BranchAuthorization::all_from(RebacPolicy::new())
}

struct Page;
impl DescribableCodec<Accounts> for Page {
    fn query() -> Accounts {
        Accounts
    }
}
impl QueryCodec<Accounts> for Page {
    const PAGE: Option<JsonPage<Accounts>> = Some(JsonPage::of::<Self>());
}

// This startup example stops before listening and accepts no credentials.
struct Closed;
impl HttpAuthenticator for Closed {
    fn authenticate(&self, _: &http::HeaderMap) -> Option<Vec<u8>> {
        None
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("supply the output directory")?,
    );
    let config = HomeConfig::new(
        HomeId::from_bytes([9; 16]),
        Arc::new(ManualClock::new(Timestamp::from_unix_micros(100))),
        CursorKey::new([3; 32]),
    );
    let (home, _) = Home::<Bank>::open(RamMedia::new(&RamDisk::new()), config)?;
    let mut routes = WorthHttpRouter::<Bank>::new();
    routes.query::<Accounts, Page>("/accounts")?;
    let contract = routes.client_contract()?;
    let ts = contract.plan(ClientTarget::TypeScript)?;
    let py = contract.plan(ClientTarget::Python)?;
    let api = contract.plan(ClientTarget::OpenApi)?;
    for (name, bundle) in [("typescript", ts), ("python", py), ("openapi", api)] {
        let report = bundle.sync_dir(root.join(name))?;
        writeln!(
            std::io::stdout().lock(),
            "{name} wrote {:?}, removed {:?}",
            report.written,
            report.removed
        )?;
    }
    let _server = WorthHttpServer::new(home, routes, Closed, HttpLimits::default())?;
    Ok(())
}
