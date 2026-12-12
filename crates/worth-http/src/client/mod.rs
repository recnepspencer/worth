//! A closed plan over the router's mounted JSON pages.
mod blake3;
mod directory;
mod openapi;
mod python;
mod typescript;

use crate::codec::{Projection, Scalar, Unsupported};
use crate::ClientContractError;
pub use directory::SyncReport;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use worth_query_host::{Derivation, Domain};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClientTarget {
    OpenApi,
    TypeScript,
    Python,
}

#[derive(Debug, serde::Serialize)]
struct Operation<'a> {
    path: &'static str,
    slug: String,
    entity: String,
    projection: &'a Projection,
}

#[derive(Debug)]
pub struct ClientContract<'a> {
    routes: Vec<Operation<'a>>,
    digest: [u8; 32],
}

#[derive(Debug, Eq, PartialEq)]
pub struct ClientBundle {
    files: BTreeMap<String, String>,
    digest: [u8; 32],
}

impl ClientBundle {
    /// Deterministic relative paths and UTF-8 file contents, excluding sync metadata.
    pub fn files(&self) -> &BTreeMap<String, String> {
        &self.files
    }
}

fn slug(name: &str) -> String {
    name.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>()
        .join("_")
}

fn quote(value: &str) -> String {
    Value::from(value).to_string()
}

fn validate<'a>(
    method: &'static str,
    path: &'static str,
    projection: Result<&'a Projection, &Unsupported>,
) -> Result<&'a Projection, ClientContractError> {
    let projection = projection.map_err(|why| match why {
        Unsupported::Codec => ClientContractError::UnsupportedCodec {
            method,
            path,
            reason: "expected a describable JSON page",
        },
        Unsupported::Shape(reason) => ClientContractError::UnsupportedShape {
            method,
            path,
            reason,
        },
    })?;
    if path.starts_with("//")
        || path.contains(['\\', '{', '}'])
        || !path.bytes().all(|b| b.is_ascii_graphic())
        || path.split('/').any(|s| matches!(s, "." | ".."))
    {
        return Err(ClientContractError::UnsupportedShape {
            method,
            path,
            reason: "expected a literal HTTP path",
        });
    }
    Ok(projection)
}

impl<'a> ClientContract<'a> {
    pub(crate) fn new(
        queries: impl Iterator<Item = (&'static str, Result<&'a Projection, &'a Unsupported>)>,
        other: impl Iterator<Item = (&'static str, &'static str)>,
    ) -> Result<Self, ClientContractError> {
        let mut mounted = BTreeMap::new();
        for (path, projection) in queries {
            mounted.insert(("GET", path), projection);
        }
        for key in other {
            mounted.insert(key, Err(&Unsupported::Codec));
        }
        let mut operations = BTreeSet::new();
        let mut entities = BTreeMap::new();
        let mut routes = Vec::new();
        for ((method, path), projection) in mounted {
            let projection = validate(method, path, projection)?;
            let op = format!("get_{}", slug(path));
            let entity = python::module_name(slug(projection.entity));
            let collision = |reason| ClientContractError::NameCollision {
                method,
                path,
                reason,
            };
            for export in [op.clone(), format!("{op}_row"), format!("{op}_path")] {
                if !operations.insert(export.clone()) {
                    return Err(collision(export));
                }
            }
            if entity.is_empty()
                || entities
                    .insert(entity.clone(), projection.entity)
                    .is_some_and(|prev| prev != projection.entity)
            {
                return Err(collision(entity));
            }
            let mut names = BTreeSet::new();
            for &(name, _) in &projection.fields {
                if !names.insert(name) {
                    return Err(collision(name.to_owned()));
                }
            }
            routes.push(Operation {
                path,
                slug: op,
                entity,
                projection,
            });
        }
        let bytes = serde_json::to_vec(&("worth.http.get.v1", &routes))
            .map_err(|_| ClientContractError::Encoding)?;
        Ok(Self {
            routes,
            digest: Derivation::new(Domain::HttpRepresentation)
                .framed(&bytes)
                .finish(),
        })
    }

    pub fn contract_digest(&self) -> [u8; 32] {
        self.digest
    }

    pub fn plan(&self, target: ClientTarget) -> Result<ClientBundle, ClientContractError> {
        for route in &self.routes {
            for &(field, scalar) in &route.projection.fields {
                if target == ClientTarget::TypeScript
                    && matches!(
                        scalar,
                        Scalar::Signed | Scalar::Unsigned | Scalar::Timestamp
                    )
                {
                    return Err(ClientContractError::LossyNumber {
                        method: "GET",
                        path: route.path,
                        reason: field,
                    });
                }
            }
        }
        let files = match target {
            ClientTarget::OpenApi => {
                BTreeMap::from([("openapi.json".into(), openapi::document(&self.routes))])
            }
            ClientTarget::TypeScript => self.modules(
                "ts",
                "index.ts",
                include_str!("runtime.ts"),
                "export * from './runtime';\n",
                typescript::emit,
            ),
            ClientTarget::Python => self.modules(
                "py",
                "__init__.py",
                include_str!("runtime.py"),
                "from .runtime import ClientResult, Problem, RequestAdapter, Response\n",
                python::emit,
            ),
        };
        Ok(ClientBundle {
            files,
            digest: self.digest,
        })
    }

    fn modules(
        &self,
        ext: &str,
        index: &str,
        runtime: &str,
        header: &str,
        emit: fn(&Operation<'_>, &mut String, &mut String) -> String,
    ) -> BTreeMap<String, String> {
        let mut files = BTreeMap::new();
        let mut exports = header.to_owned();
        files.insert(format!("runtime.{ext}"), runtime.to_owned());
        for route in &self.routes {
            let types = files
                .entry(format!("types/{}.{ext}", route.entity))
                .or_default();
            let body = emit(route, types, &mut exports);
            files.insert(format!("routes/{}.{ext}", route.slug), body);
        }
        files.insert(index.to_owned(), exports);
        files
    }
}
