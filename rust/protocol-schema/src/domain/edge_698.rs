use serde::{Deserialize, Serialize};

/// Object instance scope matching EdgeC `dcu_obj_scope_t`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Edge698Scope {
    Shared,
    PerMeter,
    Singleton,
}

impl Edge698Scope {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "SHARED" | "DCU_OBJ_SHARED" => Some(Self::Shared),
            "PER_METER" | "DCU_OBJ_PER_METER" => Some(Self::PerMeter),
            "SINGLETON" | "DCU_OBJ_SINGLETON" => Some(Self::Singleton),
            _ => None,
        }
    }

    pub const fn c_enum(self) -> &'static str {
        match self {
            Self::Shared => "DCU_OBJ_SHARED",
            Self::PerMeter => "DCU_OBJ_PER_METER",
            Self::Singleton => "DCU_OBJ_SINGLETON",
        }
    }
}

/// Implementation tier for EdgeC DCU 698 objects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Edge698Tier {
    RequiredReal = 0,
    HwGated = 1,
    NotApplicableDar5 = 2,
}

impl Edge698Tier {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "REQUIRED_REAL" | "DCU_TIER_REQUIRED_REAL" => Some(Self::RequiredReal),
            "HW_GATED" | "DCU_TIER_HW_GATED" => Some(Self::HwGated),
            "NOT_APPLICABLE_DAR5" | "DCU_TIER_NOT_APPLICABLE_DAR5" => Some(Self::NotApplicableDar5),
            _ => None,
        }
    }

    pub const fn c_enum(self) -> &'static str {
        match self {
            Self::RequiredReal => "DCU_TIER_REQUIRED_REAL",
            Self::HwGated => "DCU_TIER_HW_GATED",
            Self::NotApplicableDar5 => "DCU_TIER_NOT_APPLICABLE_DAR5",
        }
    }
}

/// Standard 698.45 Class 20 ACL attribute access rights: 0=NONE, 1=R, 2=W, 3=RW.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AclRights {
    None = 0,
    R = 1,
    W = 2,
    Rw = 3,
}

impl AclRights {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "NONE" | "0" => Some(Self::None),
            "R" | "RO" | "READ" | "1" => Some(Self::R),
            "W" | "WO" | "WRITE" | "2" => Some(Self::W),
            "RW" | "3" => Some(Self::Rw),
            _ => None,
        }
    }

    pub const fn as_u8(self) -> u8 {
        self as u8
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AclAttr {
    pub id: u8,
    pub rights: AclRights,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Edge698Acl {
    pub exclude: bool,
    pub attrs: Vec<AclAttr>,
    pub methods: Vec<u8>,
}

/// One 698.45 OI registration entry in EdgeC DCU single-source registry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edge698Object {
    pub oi: u16,
    pub class_id: u8,
    pub name: String,
    pub scope: Edge698Scope,
    pub tier: Edge698Tier,
    pub attr_mask: Vec<u8>,
    pub method_mask: Vec<u8>,
    pub read_fn: Option<String>,
    pub write_fn: Option<String>,
    pub method_fn: Option<String>,
    pub read_axdr: Option<String>,
    pub write_axdr: Option<String>,
    pub action_axdr: Option<String>,
    pub param_whitelist: bool,
    pub acl: Edge698Acl,
    pub doc: Option<String>,
}

impl Edge698Object {
    /// Convert an ID list (0..=255) into a 32-byte little-endian bitmask matching `dcu_mask_set`.
    pub fn bitmask_32(ids: &[u8]) -> [u8; 32] {
        let mut mask = [0u8; 32];
        for &id in ids {
            mask[(id >> 3) as usize] |= 1u8 << (id & 7);
        }
        mask
    }

    pub fn handler_symbols(&self) -> [(&'static str, Option<&str>); 6] {
        [
            ("read_fn", self.read_fn.as_deref()),
            ("write_fn", self.write_fn.as_deref()),
            ("method_fn", self.method_fn.as_deref()),
            ("read_axdr", self.read_axdr.as_deref()),
            ("write_axdr", self.write_axdr.as_deref()),
            ("action_axdr", self.action_axdr.as_deref()),
        ]
    }
}

/// Single-source EdgeC DCU 698.45 object & Class 20 ACL registry schema.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edge698RegistrySchema {
    pub name: String,
    pub prefix: String,
    pub schema_version: u32,
    pub objects: Vec<Edge698Object>,
}

/// Exact counts and Class 20 A-XDR ACL byte accounting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Edge698Counts {
    pub object_rows: usize,
    pub acl_objects: usize,
    pub param_ois_count: usize,
    pub acl_encoded_bytes: usize,
    pub tier_required_real_count: usize,
    pub tier_hw_gated_count: usize,
    pub tier_not_applicable_count: usize,
    pub dedup_attr_tables: usize,
    pub dedup_method_tables: usize,
}

impl Edge698RegistrySchema {
    /// Objects sorted by strictly ascending `oi` for `O(log N)` binary search.
    pub fn sorted_objects(&self) -> Vec<&Edge698Object> {
        let mut refs: Vec<&Edge698Object> = self.objects.iter().collect();
        refs.sort_by_key(|o| o.oi);
        refs
    }

    /// Objects included in Class 20 ACL (`acl.exclude == false`), sorted by ascending `oi`.
    pub fn acl_objects(&self) -> Vec<&Edge698Object> {
        self.sorted_objects()
            .into_iter()
            .filter(|o| !o.acl.exclude)
            .collect()
    }

    /// OIs marked `param_whitelist: true`, sorted ascending.
    pub fn param_ois(&self) -> Vec<u16> {
        self.sorted_objects()
            .into_iter()
            .filter(|o| o.param_whitelist)
            .map(|o| o.oi)
            .collect()
    }

    /// OIs marked `acl.exclude: true`, sorted ascending.
    pub fn acl_excluded_ois(&self) -> Vec<u16> {
        self.sorted_objects()
            .into_iter()
            .filter(|o| o.acl.exclude)
            .map(|o| o.oi)
            .collect()
    }

    /// Deduplicated non-empty `acl.attrs` lists in deterministic first-seen sorted-OI order.
    pub fn dedup_acl_attr_lists(&self) -> Vec<Vec<AclAttr>> {
        let mut out: Vec<Vec<AclAttr>> = Vec::new();
        for obj in self.acl_objects() {
            if !obj.acl.attrs.is_empty() && !out.contains(&obj.acl.attrs) {
                out.push(obj.acl.attrs.clone());
            }
        }
        out
    }

    /// Deduplicated non-empty `acl.methods` lists in deterministic first-seen sorted-OI order.
    pub fn dedup_acl_method_lists(&self) -> Vec<Vec<u8>> {
        let mut out: Vec<Vec<u8>> = Vec::new();
        for obj in self.acl_objects() {
            if !obj.acl.methods.is_empty() && !out.contains(&obj.acl.methods) {
                out.push(obj.acl.methods.clone());
            }
        }
        out
    }

    /// Exact Class 20 Attribute 2 A-XDR encoded byte length matching `cmd/dcu/dcu_698_appconn.c`:
    /// - Outer array tag `0x01` (1B) + A-XDR length of `M` (`M < 128` => 1B; else `1 + min_be_bytes(M)`)
    /// - Each included ACL object:
    ///   `head[5]` (5B) + `{0x02, 0x02, 0x01, n_attrs}` (4B) + `n_attrs * 6`
    ///   + `{0x01, n_methods}` (2B) + `n_methods * 6` = `11 + 6 * (n_attrs + n_methods)` bytes.
    pub fn axdr_acl_encoded_bytes(&self) -> usize {
        let acl_objs = self.acl_objects();
        let m = acl_objs.len();
        let header_bytes = 1 + axdr_length_field_bytes(m);
        let body_bytes: usize = acl_objs
            .iter()
            .map(|o| 11 + 6 * (o.acl.attrs.len() + o.acl.methods.len()))
            .sum();
        header_bytes + body_bytes
    }

    pub fn counts(&self) -> Edge698Counts {
        let sorted = self.sorted_objects();
        let acl_objs = self.acl_objects();
        let param_count = sorted.iter().filter(|o| o.param_whitelist).count();
        let req_real = sorted
            .iter()
            .filter(|o| o.tier == Edge698Tier::RequiredReal)
            .count();
        let hw_gated = sorted
            .iter()
            .filter(|o| o.tier == Edge698Tier::HwGated)
            .count();
        let na = sorted
            .iter()
            .filter(|o| o.tier == Edge698Tier::NotApplicableDar5)
            .count();
        Edge698Counts {
            object_rows: sorted.len(),
            acl_objects: acl_objs.len(),
            param_ois_count: param_count,
            acl_encoded_bytes: self.axdr_acl_encoded_bytes(),
            tier_required_real_count: req_real,
            tier_hw_gated_count: hw_gated,
            tier_not_applicable_count: na,
            dedup_attr_tables: self.dedup_acl_attr_lists().len(),
            dedup_method_tables: self.dedup_acl_method_lists().len(),
        }
    }
}

/// Exact A-XDR length field byte size matching `dcu_698_appconn.c:278-291`.
pub fn axdr_length_field_bytes(count: usize) -> usize {
    if count < 0x80 {
        1
    } else {
        let mut v = count;
        let mut n = 0usize;
        while v > 0 {
            v >>= 8;
            n += 1;
        }
        1 + n
    }
}
