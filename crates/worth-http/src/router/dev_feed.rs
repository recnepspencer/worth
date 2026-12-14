use super::{table::RouteEntry, WorthHttpRouter};
use crate::{client::digest_hex, ClientBundle, ClientContract, ClientTarget, Error};
use aws_lc_rs::digest::{digest, SHA256};
use std::collections::BTreeMap;
use worth_query_decl::WorthProgram;

pub(crate) enum Feed {
    Manifest(String),
    Files(ClientBundle),
}

impl Feed {
    /// The media type and body for the raw query of one request target.
    pub fn resource(&self, query: Option<&str>) -> Result<(&'static str, &str), Error> {
        match self {
            Self::Manifest(_) if query.is_some() => Err(Error::Missing),
            Self::Manifest(manifest) => Ok(("application/json", manifest)),
            Self::Files(bundle) => {
                let path = query
                    .and_then(|q| q.strip_prefix("path="))
                    .ok_or(Error::Missing)?;
                let path = path.replace("%2F", "/").replace("%2f", "/");
                if path.starts_with('/') || path.contains("..") || path.contains(['\\', '%', '&']) {
                    return Err(Error::Invalid);
                }
                let body = bundle.files().get(&path).ok_or(Error::Missing)?;
                Ok(("text/plain; charset=utf-8", body))
            }
        }
    }
}

/// Each target serves its manifest and its files at fixed paths.
const fn paths(target: ClientTarget) -> (&'static str, &'static str) {
    match target {
        ClientTarget::TypeScript => (
            "/_devtools/client-contract/typescript/manifest",
            "/_devtools/client-contract/typescript/file",
        ),
        ClientTarget::Python => (
            "/_devtools/client-contract/python/manifest",
            "/_devtools/client-contract/python/file",
        ),
        ClientTarget::OpenApi => (
            "/_devtools/client-contract/openapi/manifest",
            "/_devtools/client-contract/openapi/file",
        ),
    }
}

fn plan(contract: &ClientContract<'_>, target: ClientTarget) -> Result<[Feed; 2], Error> {
    let bundle = contract.plan(target)?;
    let digests = bundle
        .files()
        .iter()
        .map(|(path, body)| (path, digest_hex(digest(&SHA256, body.as_bytes()).as_ref())))
        .collect::<BTreeMap<_, _>>();
    let manifest = serde_json::json!({
        "contract_digest": digest_hex(&contract.contract_digest()),
        "files": digests,
    });
    Ok([Feed::Manifest(manifest.to_string()), Feed::Files(bundle)])
}

impl<P: WorthProgram> WorthHttpRouter<P> {
    /// Explicit development-server opt-in. Mount after all application routes;
    /// the first successful plan seals the router against later route changes.
    pub fn mount_dev_client_feed(&mut self, target: ClientTarget) -> Result<(), Error> {
        let (manifest, files) = paths(target);
        if self.routes.contains_key(manifest) || self.routes.contains_key(files) {
            return Err(Error::Configuration);
        }
        let feeds = plan(&self.client_contract()?, target)?;
        self.routes.extend(
            [manifest, files]
                .into_iter()
                .zip(feeds.map(RouteEntry::Feed)),
        );
        Ok(())
    }
}
