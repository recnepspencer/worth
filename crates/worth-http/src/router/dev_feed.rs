use super::WorthHttpRouter;
use crate::{client::digest_hex, ClientBundle, ClientContract, ClientTarget, Error};
use aws_lc_rs::digest::{digest, SHA256};
use std::collections::BTreeMap;
use worth_query_decl::WorthProgram;

const PREFIX: &str = "/_devtools/client-contract/";

pub(super) struct Feed {
    manifest: String,
    bundle: ClientBundle,
}

impl Feed {
    fn plan(contract: &ClientContract<'_>, target: ClientTarget) -> Result<Self, Error> {
        let bundle = contract.plan(target)?;
        let files = bundle
            .files()
            .iter()
            .map(|(path, body)| (path, digest_hex(digest(&SHA256, body.as_bytes()).as_ref())))
            .collect::<BTreeMap<_, _>>();
        let manifest = serde_json::json!({
            "contract_digest": digest_hex(&contract.contract_digest()),
            "files": files,
        })
        .to_string();
        Ok(Self { manifest, bundle })
    }
}

impl<P: WorthProgram> WorthHttpRouter<P> {
    /// Explicit development-server opt-in. Mount after all application routes;
    /// the first successful plan seals the router against later route changes.
    pub fn mount_dev_client_feed(&mut self, target: ClientTarget) -> Result<(), Error> {
        let name = match target {
            ClientTarget::TypeScript => "typescript",
            ClientTarget::Python => "python",
            ClientTarget::OpenApi => "openapi",
        };
        if self.feeds.contains_key(name)
            || self
                .queries
                .keys()
                .chain(self.actions.keys())
                .chain(self.fields.keys())
                .any(|path| path.starts_with(PREFIX))
        {
            return Err(Error::Configuration);
        }
        let feed = Feed::plan(&self.client_contract()?, target)?;
        self.feeds.insert(name, feed);
        Ok(())
    }

    pub(crate) fn dev_resource(&self, target: &str) -> Result<Option<(&'static str, &str)>, Error> {
        let Some(rest) = target.strip_prefix(PREFIX) else {
            return Ok(None);
        };
        let route = target.split_once('?').map_or(target, |(path, _)| path);
        if self.queries.contains_key(route) {
            return Ok(None);
        }
        let (name, endpoint) = rest.split_once('/').ok_or(Error::Missing)?;
        let feed = self.feeds.get(name).ok_or(Error::Missing)?;
        if endpoint == "manifest" {
            return Ok(Some(("application/json", &feed.manifest)));
        }
        let path = endpoint.strip_prefix("file?path=").ok_or(Error::Missing)?;
        let path = path.replace("%2F", "/").replace("%2f", "/");
        if path.starts_with('/') || path.contains("..") || path.contains(['\\', '%', '&']) {
            return Err(Error::Invalid);
        }
        let body = feed.bundle.files().get(&path).ok_or(Error::Missing)?;
        Ok(Some(("text/plain; charset=utf-8", body)))
    }
}
