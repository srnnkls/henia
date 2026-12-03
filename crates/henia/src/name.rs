//! The shared kernel: names and identifiers every context parses the same way.

use std::collections::BTreeSet;
use std::fmt;
use std::path::Path;
use std::str::FromStr;

pub use satz::lint::RuleId;

/// Text that does not read as the value it should name.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum NameError {
    /// The text breaks the grammar of `what`.
    #[error("invalid {what} {text:?}")]
    Invalid {
        /// The kind of value the text should name.
        what: &'static str,
        /// The rejected text.
        text: String,
    },
    /// The text is not octal permissions.
    #[error("mode must be octal permissions such as 0755, got {0:?}")]
    FileMode(String),
}

/// Defines a newtype over text accepted by `valid`, with `FromStr`,
/// `Display` and `as_str`.
macro_rules! text_name {
    ($(#[$meta:meta])* $name:ident, $what:literal, $valid:expr) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(String);

        impl $name {
            /// The canonical text.
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl ::std::str::FromStr for $name {
            type Err = $crate::name::NameError;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                let valid: fn(&str) -> bool = $valid;
                if valid(text) {
                    Ok(Self(text.to_owned()))
                } else {
                    Err($crate::name::NameError::Invalid {
                        what: $what,
                        text: text.to_owned(),
                    })
                }
            }
        }

        impl ::std::fmt::Display for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}
pub(crate) use text_name;

/// Whether `text` is `first` followed by `rest` characters.
pub(crate) fn grammar(text: &str, first: fn(char) -> bool, rest: fn(char) -> bool) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(first) && chars.all(rest)
}

fn lower_alnum(c: char) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit()
}

fn lower_dotted(c: char) -> bool {
    lower_alnum(c) || matches!(c, '.' | '_' | '-')
}

fn lower_word(c: char) -> bool {
    lower_alnum(c) || matches!(c, '_' | '-')
}

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-')
}

fn identifier_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn identifier(c: char) -> bool {
    word(c) || c == '.'
}

fn segments(text: &str, segment: fn(&str) -> bool) -> bool {
    text.split('.').all(segment)
}

fn lower_hex(text: &str, len: usize) -> bool {
    text.len() == len
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The address kinds, which no package may take.
const RESERVED_PACKAGES: [&str; 3] = ["skill", "agent", "command"];

text_name!(
    /// A package: a dependency key, `global` or the project package.
    PackageName,
    "package name",
    |text| grammar(text, lower_alnum, lower_dotted) && !RESERVED_PACKAGES.contains(&text)
);
text_name!(
    /// A skill's directory name; a dot would start a module.
    SkillName,
    "skill name",
    |text| grammar(text, lower_alnum, lower_word)
);
text_name!(
    /// A command or agent name.
    ArtifactName,
    "artifact name",
    |text| grammar(text, lower_alnum, lower_dotted)
);
text_name!(
    /// A harness: a `[harness.X]` key.
    HarnessName,
    "harness name",
    |text| grammar(text, lower_alnum, lower_word)
);
text_name!(
    /// A slot; dots separate sub-slots.
    SlotName,
    "slot name",
    |text| segments(text, |segment| grammar(segment, word, word))
);
text_name!(
    /// One segment of a module address.
    ModuleSegment,
    "module segment",
    |text| grammar(text, word, word)
);
text_name!(
    /// A heading anchor.
    Anchor,
    "anchor",
    |text| !text.is_empty()
);
text_name!(
    /// A component: a directive name.
    ComponentName,
    "component name",
    |text| grammar(text, identifier_start, identifier)
);
text_name!(
    /// A variable: a template binding or a query capture.
    VarName,
    "variable name",
    |text| grammar(text, identifier_start, identifier)
);
text_name!(
    /// A frontmatter field.
    FieldName,
    "field name",
    |text| grammar(text, identifier_start, identifier)
);
text_name!(
    /// A tool a harness maps.
    ToolName,
    "tool name",
    |text| grammar(text, identifier_start, identifier)
);
text_name!(
    /// A relative, normalized path that cannot leave its root.
    RelPath,
    "relative path",
    |text| !text.contains('\\')
        && text
            .split('/')
            .all(|segment| !matches!(segment, "" | "." | ".."))
);
text_name!(
    /// Non-empty `.`-joined segments.
    DottedPath,
    "dotted path",
    |text| segments(text, |segment| !segment.is_empty())
);
text_name!(
    /// A SHA-256 digest in lowercase hex.
    Sha256,
    "sha256",
    |text| lower_hex(text, 64)
);
text_name!(
    /// The first 12 lowercase hex characters of a SHA-256 digest.
    Revision12,
    "revision",
    |text| lower_hex(text, 12)
);
text_name!(
    /// A git commit hash.
    CommitId,
    "commit id",
    |text| lower_hex(text, 40)
);
text_name!(
    /// A shell command line.
    CommandLine,
    "command line",
    |text| !text.trim().is_empty()
);
text_name!(
    /// An embedded or layered harness profile.
    ProfileName,
    "profile name",
    |text| grammar(text, lower_alnum, lower_word)
);
/// A profile a harness table names: `<profile>` in the embedded, user and
/// project layers, or `<package>:<profile>`, offered by the package.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProfileRef {
    package: Option<PackageName>,
    name: ProfileName,
}

impl ProfileRef {
    /// The offering package, when named.
    #[must_use]
    pub fn package(&self) -> Option<&PackageName> {
        self.package.as_ref()
    }

    /// The profile.
    #[must_use]
    pub fn name(&self) -> &ProfileName {
        &self.name
    }
}

impl FromStr for ProfileRef {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, NameError> {
        let (package, name) = match text.split_once(':') {
            Some((package, name)) => (Some(package.parse()?), name),
            None => (None, text),
        };
        Ok(Self {
            package,
            name: name.parse()?,
        })
    }
}

impl fmt::Display for ProfileRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(package) = &self.package {
            write!(f, "{package}:")?;
        }
        write!(f, "{}", self.name)
    }
}

text_name!(
    /// A profile `[*.files.<id>]` or `[config.<id>]` key.
    FileName,
    "file name",
    |text| grammar(text, word, word)
);

impl RelPath {
    /// The path.
    #[must_use]
    pub fn as_path(&self) -> &Path {
        Path::new(&self.0)
    }
}

impl Sha256 {
    /// The digest of `bytes`.
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        use sha2::Digest as _;
        Self(hex(&sha2::Sha256::digest(bytes)))
    }

    /// Its first 12 hex characters.
    #[must_use]
    pub fn revision(&self) -> Revision12 {
        Revision12(self.0[..12].to_owned())
    }
}

/// Lowercase hex of `bytes`.
pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// File permissions; `0644` when a profile names none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileMode(u32);

impl FileMode {
    /// The permission bits.
    #[must_use]
    pub fn bits(self) -> u32 {
        self.0
    }
}

impl Default for FileMode {
    fn default() -> Self {
        Self(0o644)
    }
}

impl FromStr for FileMode {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, NameError> {
        u32::from_str_radix(text, 8)
            .ok()
            .filter(|bits| *bits <= 0o777)
            .map(Self)
            .ok_or_else(|| NameError::FileMode(text.to_owned()))
    }
}

impl fmt::Display for FileMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04o}", self.0)
    }
}

/// At least one value, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NonEmpty<T>(Vec<T>);

impl<T> NonEmpty<T> {
    /// The values, unless there are none.
    #[must_use]
    pub fn new(values: Vec<T>) -> Option<Self> {
        (!values.is_empty()).then_some(Self(values))
    }

    /// The first value.
    #[must_use]
    pub fn first(&self) -> &T {
        &self.0[0]
    }

    /// The values in order.
    pub fn iter(&self) -> std::slice::Iter<'_, T> {
        self.0.iter()
    }

    /// The values as a slice.
    #[must_use]
    pub fn as_slice(&self) -> &[T] {
        &self.0
    }
}

impl<'a, T> IntoIterator for &'a NonEmpty<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<'a, T> IntoIterator for &'a NonEmptySet<T> {
    type Item = &'a T;
    type IntoIter = std::collections::btree_set::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

/// At least one distinct value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NonEmptySet<T>(BTreeSet<T>);

impl<T: Ord> NonEmptySet<T> {
    /// The values, unless there are none.
    #[must_use]
    pub fn new(values: BTreeSet<T>) -> Option<Self> {
        (!values.is_empty()).then_some(Self(values))
    }

    /// The one value.
    #[must_use]
    pub fn from_one(value: T) -> Self {
        Self(BTreeSet::from([value]))
    }

    /// Whether `value` is among the values.
    #[must_use]
    pub fn contains(&self, value: &T) -> bool {
        self.0.contains(value)
    }

    /// The values in order.
    pub fn iter(&self) -> std::collections::btree_set::Iter<'_, T> {
        self.0.iter()
    }
}
