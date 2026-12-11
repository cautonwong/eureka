use serde::{Deserialize, Serialize};

/// Inclusive 16-bit parameter id domain. The generated table never materializes
/// one row per id; a range row covers `last - first + 1` ids.
pub const PARAM_ID_DOMAIN: u32 = 65_536;

/// Row layout of a parameter table.
///
/// `Tuple` is the legacy per-id tuple model. `Compact` stores
/// `(first, count, len, addr)` rows and derives `size`, `offset`, and
/// `return_code` at lookup time, matching the hand-written firmware table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ParameterLayout {
    #[default]
    Tuple,
    Compact,
}

impl ParameterLayout {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tuple => "tuple",
            Self::Compact => "compact",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text.to_ascii_lowercase().as_str() {
            "tuple" => Some(Self::Tuple),
            "compact" => Some(Self::Compact),
            _ => None,
        }
    }
}

/// A profile table is the base definition; a customer table is a fragment that
/// is merged into exactly one profile before code generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ParameterRole {
    Profile,
    Customer,
}

impl ParameterRole {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Profile => "profile",
            Self::Customer => "customer",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text.to_ascii_lowercase().as_str() {
            "profile" | "base" => Some(Self::Profile),
            "customer" | "fragment" => Some(Self::Customer),
            _ => None,
        }
    }
}

/// Declared rule for how a customer fragment may touch a base entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ParameterMerge {
    /// Add-only. Any id overlap with an existing row is an error.
    Append,
    /// Add disjoint rows and replace whole entries whose base row opted in
    /// with `overridable: true`.
    Override,
}

impl ParameterMerge {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Append => "append",
            Self::Override => "override",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text.to_ascii_lowercase().as_str() {
            "append" | "add" => Some(Self::Append),
            "override" | "replace" => Some(Self::Override),
            _ => None,
        }
    }
}

/// Inclusive id span. Every entry is a range so 65,536 ids stay a handful of
/// rows instead of a 786 KB row-per-id table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct IdRange {
    pub first: u16,
    pub last: u16,
}

impl IdRange {
    pub const fn single(id: u16) -> Self {
        Self {
            first: id,
            last: id,
        }
    }

    /// Number of ids covered; a reversed range contributes zero so validation
    /// reports the ordering error instead of overflowing.
    pub fn count(self) -> u32 {
        if self.last >= self.first {
            u32::from(self.last - self.first) + 1
        } else {
            0
        }
    }

    pub fn overlaps(self, other: Self) -> bool {
        self.first <= other.last && other.first <= self.last
    }
}

/// One declared parameter range. `addr`, `size` and `offset` are the
/// per-id tuple returned by the generated lookup; `return_code` is carried
/// alongside so a range can express a firmware status without a second table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParameterEntry {
    pub range: IdRange,
    pub return_code: i32,
    pub addr: u32,
    pub size: u32,
    pub offset: u32,
    /// Base rows default to immutable. A customer fragment can only replace a
    /// whole entry through `merge: override` when this is true.
    pub overridable: bool,
    /// Optional `init_*` default-data symbol. It lives in a side table, never
    /// in the `(return_code, addr, size, offset)` tuple.
    pub default_symbol: Option<String>,
    /// Prefix-init repeat count (`same` in the hand-written firmware table).
    pub repeat: u16,
    /// Bytes per id for `layout: compact`; the tuple layout leaves it unset.
    #[serde(default)]
    pub item_len: Option<u32>,
}

/// `kind: parameter_table` document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParameterTableSchema {
    pub name: String,
    pub prefix: String,
    pub role: ParameterRole,
    /// Profile name a customer fragment merges into; profile tables leave it
    /// unset.
    pub merges_into: Option<String>,
    pub merge: ParameterMerge,
    /// Row layout; `Tuple` keeps the legacy per-id tuple model.
    #[serde(default)]
    pub layout: ParameterLayout,
    /// Maximum number of ids the table may cover (1..=65536).
    pub capacity: u32,
    /// Name of the legacy four-field view parsed by
    /// `tools/checks/check_param_tables.py`.
    pub legacy_symbol: String,
    /// Id ranges initialized by a direct byte copy. All other default data
    /// follows the prefix/repeat rule.
    pub init_direct: Vec<IdRange>,
    pub entries: Vec<ParameterEntry>,
}

impl ParameterTableSchema {
    pub fn id_count(&self) -> u64 {
        self.entries
            .iter()
            .map(|entry| u64::from(entry.range.count()))
            .sum()
    }

    pub fn sorted_entries(&self) -> Vec<&ParameterEntry> {
        let mut rows: Vec<&ParameterEntry> = self.entries.iter().collect();
        rows.sort_by_key(|entry| (entry.range.first, entry.range.last));
        rows
    }

    pub fn sorted_init_direct(&self) -> Vec<IdRange> {
        let mut ranges = self.init_direct.clone();
        ranges.sort_by_key(|range| (range.first, range.last));
        ranges
    }
}
