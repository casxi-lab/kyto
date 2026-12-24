//! What every document of the tool has in common: the two keys that name its
//! format, and the forms of names and lines of text.

use std::fmt;

use serde::Deserialize;

/// A version of a format that the tool reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Version {
    V1,
    V2,
}

impl Version {
    /// The `format_version` of a document of this version.
    pub fn number(self) -> i64 {
        match self {
            Version::V1 => 1,
            Version::V2 => 2,
        }
    }
}

/// The `format` and `format_version` of a document. They are read before the
/// rest, so that a document of another format or version is named as such.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Header {
    pub format: String,
    pub format_version: i64,
}

impl Header {
    /// Takes the header out of the table of a document.
    pub(crate) fn take(table: &mut toml::Table) -> Result<Self, toml::de::Error> {
        let keys = ["format", "format_version"].map(|key| table.remove_entry(key));
        toml::Table::from_iter(keys.into_iter().flatten()).try_into()
    }

    /// Whether the document is of `format` and `version`.
    pub fn is(&self, format: &str, version: i64) -> bool {
        self.format == format && self.format_version == version
    }

    /// The version of `format` that the document is of; `None` for another
    /// format or a version that the tool does not read.
    pub fn version(&self, format: &str) -> Option<Version> {
        [Version::V1, Version::V2]
            .into_iter()
            .find(|version| self.is(format, version.number()))
    }
}

/// Where `table` has the first of `paths` that it has, a key or a word that
/// only version 2 of the format has. A path is keys joined by `.`, where `*`
/// is any key and a list stands for each of its items; `=` and a word at its
/// end ask for that string.
pub(crate) fn first_new(table: &toml::Table, paths: &[&str]) -> Option<String> {
    type Found<'t> = Vec<(String, &'t toml::Value)>;
    fn items<'t>(values: &Found<'t>) -> Found<'t> {
        let items = values.iter().flat_map(|(at, value)| match value {
            toml::Value::Array(items) => {
                let item = |(index, item)| (format!("{at}[{index}]"), item);
                items.iter().enumerate().map(item).collect()
            }
            value => vec![(at.clone(), *value)],
        });
        items.collect()
    }
    fn under<'t>(at: &str, table: &'t toml::Table, key: &str) -> Found<'t> {
        let named = table.iter().filter(|(name, _)| key == "*" || *name == key);
        named
            .map(|(name, value)| (format!("{at}{name}"), value))
            .collect()
    }
    paths.iter().find_map(|path| {
        let (keys, word) = match path.split_once('=') {
            Some((keys, word)) => (keys, Some(word)),
            None => (*path, None),
        };
        let mut keys = keys.split('.');
        let mut found = under("", table, keys.next()?);
        for key in keys {
            let tables = items(&found);
            let tables = tables
                .iter()
                .filter_map(|(at, value)| Some((at, value.as_table()?)));
            found = tables
                .flat_map(|(at, table)| under(&format!("{at}."), table, key))
                .collect();
        }
        match word {
            Some(word) => {
                let mut words = items(&found).into_iter();
                let (at, _) = words.find(|(_, value)| value.as_str() == Some(word))?;
                Some(format!("{at} = \"{word}\""))
            }
            None => found.into_iter().next().map(|(at, _)| at),
        }
    })
}

impl fmt::Display for Header {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "\"{}\" version {}", self.format, self.format_version)
    }
}

/// Whether `text` is a name: a lowercase ASCII letter, then lowercase
/// letters, digits, `_` and `-`, at most 64 bytes.
pub(crate) fn is_name(text: &str) -> bool {
    let mut bytes = text.bytes();
    text.len() <= 64
        && bytes.next().is_some_and(|byte| byte.is_ascii_lowercase())
        && bytes.all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
}

/// Whether `text` is one line of text: not empty, without control characters
/// and without white space at either end.
pub(crate) fn is_line_text(text: &str) -> bool {
    !text.is_empty() && !text.chars().any(char::is_control) && text.trim() == text
}

/// Whether every array and table in `value` has at most 100 items.
pub(crate) fn bounded(value: &toml::Value) -> bool {
    match value {
        toml::Value::Array(items) => items.len() <= 100 && items.iter().all(bounded),
        toml::Value::Table(table) => table.len() <= 100 && table.values().all(bounded),
        _ => true,
    }
}

/// The reason given when a value is not a name.
pub(crate) const NOT_A_NAME: &str =
    "a name is a lowercase ASCII letter, then lowercase letters, digits, _ and -";

/// Defines an enum whose values have names in documents, with `ALL`, every
/// value in order, `name()`, the name of a value, and `Display` as the name.
macro_rules! named_enum {
    (
        $(#[$meta:meta])*
        pub enum $ty:ident { $($(#[$doc:meta])* $value:ident = $name:literal,)* }
    ) => {
        $(#[$meta])*
        pub enum $ty { $($(#[$doc])* $value,)* }

        impl $ty {
            /// Every value, in order.
            pub const ALL: [$ty; [$($name),*].len()] = [$($ty::$value),*];

            /// The name of the value in documents.
            pub fn name(self) -> &'static str {
                match self { $($ty::$value => $name,)* }
            }
        }

        impl std::fmt::Display for $ty {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.name())
            }
        }
    };
}
pub(crate) use named_enum;

/// Returns `Err(invalid(at, rule))` of the calling module for the first
/// listed value that breaks its rule, each written `at => kept, rule;`.
macro_rules! check {
    ($($at:expr => $kept:expr, $rule:expr;)+) => {
        $(if !$kept {
            return Err(invalid($at, $rule));
        })+
    };
}
pub(crate) use check;
