//! A closed plan over the router's mounted JSON pages and actions.
mod directory;
mod openapi;
mod python;
mod typescript;

use crate::codec::{ActionShape, Projection, Scalar, Unsupported};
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

#[derive(Debug, serde::Serialize)]
struct Post<'a> {
    path: &'static str,
    slug: String,
    shape: &'a ActionShape,
}

enum Mounted<'a> {
    Get(&'a Projection),
    Post(&'a ActionShape),
}

#[derive(Debug)]
pub struct ClientContract<'a> {
    routes: Vec<Operation<'a>>,
    actions: Vec<Post<'a>>,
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

pub(crate) fn digest_hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(64), |mut out, byte| {
            out.push_str(&format!("{byte:02x}"));
            out
        })
}

fn validate<'a>(
    method: &'static str,
    path: &'static str,
    mount: Result<Mounted<'a>, &Unsupported>,
) -> Result<Mounted<'a>, ClientContractError> {
    let mount = mount.map_err(|why| match why {
        Unsupported::Codec => ClientContractError::UnsupportedCodec {
            method,
            path,
            reason: "expected a describable JSON codec",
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
    let unique = |fields: &[(&'static str, Scalar)]| {
        let mut names = BTreeSet::new();
        for &(name, _) in fields {
            if !names.insert(name) {
                return Err(ClientContractError::NameCollision {
                    method,
                    path,
                    reason: name.to_owned(),
                });
            }
        }
        Ok(())
    };
    match mount {
        Mounted::Get(projection) => unique(&projection.fields)?,
        Mounted::Post(shape) => {
            unique(&shape.input)?;
            unique(&shape.output)?;
        }
    }
    Ok(mount)
}

impl<'a> ClientContract<'a> {
    pub(crate) fn new(
        queries: impl Iterator<Item = (&'static str, Result<&'a Projection, &'a Unsupported>)>,
        actions: impl Iterator<Item = (&'static str, Option<&'a ActionShape>)>,
        other: impl Iterator<Item = (&'static str, &'static str)>,
    ) -> Result<Self, ClientContractError> {
        let mut mounted = BTreeMap::new();
        for (path, projection) in queries {
            mounted.insert(("GET", path), projection.map(Mounted::Get));
        }
        for (path, shape) in actions {
            mounted.insert(
                ("POST", path),
                shape.map(Mounted::Post).ok_or(&Unsupported::Codec),
            );
        }
        for key in other {
            mounted.insert(key, Err(&Unsupported::Codec));
        }
        let mut operations = BTreeSet::new();
        let mut entities = BTreeMap::new();
        let mut routes = Vec::new();
        let mut actions = Vec::new();
        for ((method, path), mount) in mounted {
            let mount = validate(method, path, mount)?;
            let op = format!("{}_{}", method.to_ascii_lowercase(), slug(path));
            let collision = |reason| ClientContractError::NameCollision {
                method,
                path,
                reason,
            };
            let suffixes: &[&str] = match mount {
                Mounted::Get(_) => &["", "_row", "_path"],
                Mounted::Post(_) => &["", "_input", "_output", "_path"],
            };
            for suffix in suffixes {
                let export = format!("{op}{suffix}");
                if !operations.insert(export.clone()) {
                    return Err(collision(export));
                }
            }
            let projection = match mount {
                Mounted::Get(projection) => projection,
                Mounted::Post(shape) => {
                    actions.push(Post {
                        path,
                        slug: op,
                        shape,
                    });
                    continue;
                }
            };
            let entity = python::module_name(slug(projection.entity));
            if entity.is_empty()
                || entities
                    .insert(entity.clone(), projection.entity)
                    .is_some_and(|prev| prev != projection.entity)
            {
                return Err(collision(entity));
            }
            routes.push(Operation {
                path,
                slug: op,
                entity,
                projection,
            });
        }
        let bytes = if actions.is_empty() {
            serde_json::to_vec(&("worth.http.get.v1", &routes))
        } else {
            serde_json::to_vec(&("worth.http.client.v1", &routes, &actions))
        }
        .map_err(|_| ClientContractError::Encoding)?;
        Ok(Self {
            routes,
            actions,
            digest: Derivation::new(Domain::HttpRepresentation)
                .framed(&bytes)
                .finish(),
        })
    }

    pub fn contract_digest(&self) -> [u8; 32] {
        self.digest
    }

    pub fn plan(&self, target: ClientTarget) -> Result<ClientBundle, ClientContractError> {
        if target == ClientTarget::TypeScript {
            let queries = self
                .routes
                .iter()
                .map(|route| ("GET", route.path, &route.projection.fields));
            let actions = self.actions.iter().flat_map(|route| {
                [&route.shape.input, &route.shape.output].map(|fields| ("POST", route.path, fields))
            });
            for (method, path, fields) in queries.chain(actions) {
                for &(field, scalar) in fields {
                    if matches!(
                        scalar,
                        Scalar::Signed | Scalar::Unsigned | Scalar::Timestamp
                    ) {
                        return Err(ClientContractError::LossyNumber {
                            method,
                            path,
                            reason: field,
                        });
                    }
                }
            }
        }
        let files = match target {
            ClientTarget::OpenApi => {
                BTreeMap::from([("openapi.json".into(), openapi::document(&self.routes, &self.actions))])
            }
            ClientTarget::TypeScript => self.modules(
                "ts",
                "index.ts",
                include_str!("runtime.ts"),
                "export * from './runtime';\n",
                typescript::emit,
                typescript::action,
            ),
            ClientTarget::Python => self.modules(
                "py",
                "__init__.py",
                include_str!("runtime.py"),
                "from .runtime import ActionAdapter, ActionResult, ClientResult, Problem, RequestAdapter, Response\n",
                python::emit,
                python::action,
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
        action: fn(&Post<'_>, &mut String) -> String,
    ) -> BTreeMap<String, String> {
        let mut files = BTreeMap::new();
        let mut exports = header.to_owned();
        files.insert(format!("runtime.{ext}"), runtime.replace("\r\n", "\n"));
        for route in &self.routes {
            let types = files
                .entry(format!("types/{}.{ext}", route.entity))
                .or_default();
            let body = emit(route, types, &mut exports);
            files.insert(format!("routes/{}.{ext}", route.slug), body);
        }
        for route in &self.actions {
            files.insert(
                format!("routes/{}.{ext}", route.slug),
                action(route, &mut exports),
            );
        }
        files.insert(index.to_owned(), exports);
        files
    }
}
