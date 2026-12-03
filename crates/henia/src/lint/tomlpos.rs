//! Where a dotted henia.toml key is defined, searching the layers in
//! precedence order.

use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::path::PathBuf;

use toml::de::{DeTable, DeValue};

use super::{LayerSource, Location};

/// A layer's key paths and the line and column of each one's first
/// definition.
type Keys = BTreeMap<String, (NonZeroU32, NonZeroU32)>;

/// Each layer's keys.
pub(super) struct KeyLocator {
    layers: Vec<(PathBuf, Keys)>,
}

impl KeyLocator {
    /// The keys of `texts`, highest precedence first; a layer that fails to
    /// parse holds the keys before the error.
    pub(super) fn new(texts: &[LayerSource]) -> Self {
        let layers = texts
            .iter()
            .filter_map(|layer| {
                let path = layer.path()?.to_owned();
                let (table, _) = DeTable::parse_recoverable(&layer.text);
                let mut keys = BTreeMap::new();
                walk(table.get_ref(), "", &layer.text, &mut keys);
                Some((path, keys))
            })
            .collect();
        Self { layers }
    }

    /// The first definition of `key`, or of its nearest defined parent, in
    /// the highest-precedence layer that has one; else the start of the
    /// first layer.
    pub(super) fn locate(&self, key: &str) -> Location {
        let mut current = Some(key);
        while let Some(key) = current {
            for (path, keys) in &self.layers {
                if let Some(&(line, column)) = keys.get(key) {
                    return Location::Point {
                        path: path.clone(),
                        line,
                        column,
                    };
                }
            }
            current = key.rsplit_once('.').map(|(parent, _)| parent);
        }
        self.layers
            .first()
            .map_or(Location::Nowhere, |(path, _)| Location::Point {
                path: path.clone(),
                line: NonZeroU32::MIN,
                column: NonZeroU32::MIN,
            })
    }
}

fn walk(table: &DeTable<'_>, prefix: &str, text: &str, keys: &mut Keys) {
    for (key, value) in table {
        let path = if prefix.is_empty() {
            key.get_ref().to_string()
        } else {
            format!("{prefix}.{}", key.get_ref())
        };
        keys.entry(path.clone())
            .or_insert_with(|| position(text, expression_start(text, key.span().start)));
        match value.get_ref() {
            DeValue::Table(inner) => walk(inner, &path, text, keys),
            DeValue::Array(items) => {
                for item in items {
                    if let DeValue::Table(inner) = item.get_ref() {
                        walk(inner, &path, text, keys);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Where the expression holding the key at `offset` starts: the first key of
/// its line, inside a table header's brackets.
fn expression_start(text: &str, offset: usize) -> usize {
    let line = text
        .get(..offset)
        .and_then(|before| before.rfind('\n'))
        .map_or(0, |at| at + 1);
    let rest = text.get(line..).unwrap_or_default();
    line + rest.len() - rest.trim_start_matches([' ', '\t', '[']).len()
}

/// The 1-based line and byte column of `offset` in `text`.
fn position(text: &str, offset: usize) -> (NonZeroU32, NonZeroU32) {
    let before = text.get(..offset).unwrap_or(text);
    let line = u32::try_from(before.matches('\n').count() + 1).unwrap_or(u32::MAX);
    let column =
        u32::try_from(offset - before.rfind('\n').map_or(0, |at| at + 1) + 1).unwrap_or(u32::MAX);
    (
        NonZeroU32::new(line).unwrap_or(NonZeroU32::MIN),
        NonZeroU32::new(column).unwrap_or(NonZeroU32::MIN),
    )
}
