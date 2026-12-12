//! A closed plan over the router's mounted wire codecs.
mod directory;
mod modules;
mod openapi;
mod python;
mod typescript;

use crate::codec::{ActionShape, FieldKind, JsonField, PageShape, Projection, Scalar, Unsupported};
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
    projection: &'a PageShape,
    live: String,
}

#[derive(Debug, serde::Serialize)]
struct Post<'a> {
    path: &'static str,
    slug: String,
    shape: &'a ActionShape,
}

#[derive(Debug, serde::Serialize)]
struct Group {
    path: &'static str,
    slug: String,
    key: Scalar,
}

#[derive(Debug, serde::Serialize)]
struct Media {
    path: &'static str,
    slug: String,
    field: &'static str,
}

enum Mounted<'a> {
    Get(&'a PageShape),
    Group(Scalar),
    Blob(&'static str),
    Post(&'a ActionShape),
}

#[derive(Debug)]
pub struct ClientContract<'a> {
    routes: Vec<Operation<'a>>,
    actions: Vec<Post<'a>>,
    groups: Vec<Group>,
    media: Vec<Media>,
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
    fn validate_fields(
        fields: &[JsonField],
        path: &'static str,
    ) -> Result<(), ClientContractError> {
        unique(fields.iter().map(|f| f.name), "POST", path)?;
        for f in fields {
            if let FieldKind::Record(children) = &f.kind {
                validate_fields(children, path)?;
            }
        }
        Ok(())
    }
    fn unique(
        names: impl Iterator<Item = &'static str>,
        method: &'static str,
        path: &'static str,
    ) -> Result<(), ClientContractError> {
        let mut seen = BTreeSet::new();
        for name in names {
            if !seen.insert(name) {
                return Err(ClientContractError::NameCollision {
                    method,
                    path,
                    reason: name.to_owned(),
                });
            }
        }
        Ok(())
    }
    match mount {
        Mounted::Group(_) | Mounted::Blob(_) => {}
        Mounted::Get(projection) => unique(projection.fields.iter().map(|f| f.0), method, path)?,
        Mounted::Post(shape) => {
            validate_fields(&shape.input, path)?;
            validate_fields(&shape.output, path)?;
        }
    }
    Ok(mount)
}

#[derive(Default)]
struct Names {
    exports: BTreeSet<String>,
    entities: BTreeMap<String, &'static str>,
}

impl Names {
    fn claim(
        &mut self,
        prefix: &str,
        path: &'static str,
        suffixes: &[&str],
        method: &'static str,
    ) -> Result<String, ClientContractError> {
        let op = format!("{prefix}_{}", slug(path));
        for suffix in suffixes {
            let export = format!("{op}{suffix}");
            if !self.exports.insert(export.clone()) {
                return Err(ClientContractError::NameCollision {
                    method,
                    path,
                    reason: export,
                });
            }
        }
        Ok(op)
    }

    fn page<'a>(
        &mut self,
        path: &'static str,
        projection: &'a PageShape,
    ) -> Result<Operation<'a>, ClientContractError> {
        let slug = self.claim("get", path, &["", "_row", "_path"], "GET")?;
        let live = self.claim("live", path, &[""], "GET")?;
        let entity = python::module_name(self::slug(projection.entity));
        if entity.is_empty()
            || self
                .entities
                .insert(entity.clone(), projection.entity)
                .is_some_and(|prev| prev != projection.entity)
        {
            return Err(ClientContractError::NameCollision {
                method: "GET",
                path,
                reason: entity,
            });
        }
        Ok(Operation {
            path,
            slug,
            entity,
            projection,
            live,
        })
    }
}

impl<'a> ClientContract<'a> {
    pub(crate) fn new(
        queries: impl Iterator<Item = (&'static str, Result<&'a Projection, &'a Unsupported>)>,
        actions: impl Iterator<Item = (&'static str, Option<&'a ActionShape>)>,
        other: impl Iterator<Item = (&'static str, &'static str, Option<&'static str>)>,
    ) -> Result<Self, ClientContractError> {
        let mut mounted = BTreeMap::new();
        for (path, projection) in queries {
            mounted.insert(
                ("GET", path),
                projection.map(|shape| match shape {
                    Projection::Page(page) => Mounted::Get(page),
                    Projection::Group(key) => Mounted::Group(*key),
                }),
            );
        }
        for (path, shape) in actions {
            mounted.insert(
                ("POST", path),
                shape.map(Mounted::Post).ok_or(&Unsupported::Codec),
            );
        }
        for (method, path, field) in other {
            mounted.insert(
                (method, path),
                field.map(Mounted::Blob).ok_or(&Unsupported::Codec),
            );
        }
        let mut names = Names::default();
        let mut routes = Vec::new();
        let mut actions = Vec::new();
        let mut groups = Vec::new();
        let mut media = Vec::new();
        for ((method, path), mount) in mounted {
            match validate(method, path, mount)? {
                Mounted::Get(page) => routes.push(names.page(path, page)?),
                Mounted::Group(key) => groups.push(Group {
                    path,
                    slug: names.claim("live", path, &[""], method)?,
                    key,
                }),
                Mounted::Blob(field) => media.push(Media {
                    path,
                    slug: names.claim("media", path, &[""], method)?,
                    field,
                }),
                Mounted::Post(shape) => actions.push(Post {
                    path,
                    slug: names.claim("post", path, &["", "_input", "_output", "_path"], method)?,
                    shape,
                }),
            }
        }
        let bytes =
            serde_json::to_vec(&("worth.http.client.v1", &routes, &actions, &groups, &media))
                .map_err(|_| ClientContractError::Encoding)?;
        Ok(Self {
            routes,
            actions,
            groups,
            media,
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
            let queries = self.routes.iter().flat_map(|route| {
                route
                    .projection
                    .fields
                    .iter()
                    .map(|&(field, kind)| ("GET", route.path, field, kind))
            });
            for route in &self.actions {
                if let Some(reason) = route
                    .shape
                    .input
                    .iter()
                    .chain(&route.shape.output)
                    .find_map(JsonField::wide)
                {
                    return Err(ClientContractError::LossyNumber {
                        method: "POST",
                        path: route.path,
                        reason,
                    });
                }
            }
            let keys = self
                .groups
                .iter()
                .map(|group| ("WS", group.path, "key", group.key));
            for (method, path, field, scalar) in queries.chain(keys) {
                if scalar.wide() {
                    return Err(ClientContractError::LossyNumber {
                        method,
                        path,
                        reason: field,
                    });
                }
            }
        }
        let files = match target {
            ClientTarget::OpenApi => {
                BTreeMap::from([("openapi.json".into(), openapi::document(self))])
            }
            ClientTarget::TypeScript => modules::TYPESCRIPT.emit(self),
            ClientTarget::Python => modules::PYTHON.emit(self),
        };
        Ok(ClientBundle {
            files,
            digest: self.digest,
        })
    }
}
