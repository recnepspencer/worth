//! Domain sections are complete typed columns. The admitting host supplies
//! the decoder for each allowed name, never the manifest publisher.
use worth_query_decl::{BoundedString, WorthBinaryValue};
use worth_value::{decode_admitted, encode_column, DecodeBudget, InlineBytes};

use crate::Error;

const MAX_SECTION: usize = 4096;
const MAX_KEY: usize = 64;

/// One signed domain declaration, keyed by lowercase dotted components.
#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(namespace = "worth.jobs.plugin_section")]
pub struct PluginSection {
    key: BoundedString<MAX_KEY>,
    column: InlineBytes,
}

/// The type a host accepts under one section key.
pub struct SectionSchema<'a> {
    key: &'a str,
    validate: fn(&PluginSection) -> Result<(), Error>,
}

impl<'a> SectionSchema<'a> {
    pub fn of<T: worth_value::WorthBinaryValue>(key: &'a str) -> Self {
        Self {
            key,
            validate: |section| section.decode::<T>().map(drop),
        }
    }
}

impl PluginSection {
    pub fn new<T: worth_value::WorthBinaryValue>(key: &str, value: &T) -> Result<Self, Error> {
        let section = Self {
            key: BoundedString::new(key).map_err(|_| Error::ManifestRefused)?,
            column: InlineBytes::try_new(encode_column(value)?.into_vec())?,
        };
        section.check()?;
        Ok(section)
    }

    pub fn key(&self) -> &str {
        self.key.as_str()
    }

    pub fn decode<T: worth_value::WorthBinaryValue>(&self) -> Result<T, Error> {
        let bytes = self.column.as_bytes();
        let value = decode_admitted::<T>(bytes, DecodeBudget::new(MAX_SECTION, 16, 4096))
            .map_err(|_| Error::ManifestRefused)?;
        if encode_column(&value)?.as_bytes() != bytes {
            return Err(Error::ManifestRefused);
        }
        Ok(value)
    }

    pub(super) fn canonicalize(sections: &mut [Self]) -> Result<(), Error> {
        if sections.len() > 16 {
            return Err(Error::ManifestRefused);
        }
        sections.sort_by(|a, b| a.key().cmp(b.key()));
        let mut previous = None;
        for section in sections {
            section.check()?;
            if previous == Some(section.key()) {
                return Err(Error::ManifestRefused);
            }
            previous = Some(section.key());
        }
        Ok(())
    }

    fn check(&self) -> Result<(), Error> {
        let valid = self.key().split('.').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_".contains(&b))
        });
        if !valid || !(9..=MAX_SECTION).contains(&self.column.as_bytes().len()) {
            return Err(Error::ManifestRefused);
        }
        Ok(())
    }

    pub(super) fn admit(&self, schemas: &[SectionSchema<'_>]) -> Result<(), Error> {
        let mut matches = schemas.iter().filter(|schema| schema.key == self.key());
        let schema = matches.next().ok_or(Error::ManifestRefused)?;
        if matches.next().is_some() {
            return Err(Error::ManifestRefused);
        }
        (schema.validate)(self)
    }
}
