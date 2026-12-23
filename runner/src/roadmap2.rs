//! Roadmap 2 local primitives (phases 3-6 slices).
//!
//! This module is intentionally self-contained and dependency-free. It
//! provides three honest, purely local building blocks:
//!
//! 1. A last-writer-wins (LWW) CRDT register/map merge.
//! 2. A deny-by-default policy gate for AI and physical actions.
//! 3. An offline bundle manifest with SHA-256 content hashes.
//!
//! It does **not** implement networking/synchronisation, AI execution,
//! physical actuation, bundle file I/O, or signing. In particular, a bundle
//! manifest hash detects content changes relative to a trusted manifest; by
//! itself it does not authenticate who produced the bundle.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt;

// ---------------------------------------------------------------------------
// 1. LWW CRDT
// ---------------------------------------------------------------------------

/// Logical timestamp for an LWW write.
///
/// Ordering is by `counter` first and then lexicographically by `replica`,
/// which gives concurrent writes at the same counter a deterministic winner
/// on every replica. Replica identifiers should be unique per writer; if two
/// different values somehow arrive with the exact same stamp, merge falls
/// back to comparing the values so the result is still order-independent.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Stamp {
    pub counter: u64,
    pub replica: String,
}

impl Stamp {
    pub fn new(counter: u64, replica: impl Into<String>) -> Self {
        Self {
            counter,
            replica: replica.into(),
        }
    }
}

/// A single last-writer-wins register. `None` is a tombstone: a deletion that
/// participates in merge like any other write, so an older value arriving
/// later cannot resurrect a deleted entry.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LwwRegister<T> {
    value: Option<T>,
    stamp: Stamp,
}

impl<T> LwwRegister<T> {
    pub fn new(value: T, stamp: Stamp) -> Self {
        Self {
            value: Some(value),
            stamp,
        }
    }

    pub fn tombstone(stamp: Stamp) -> Self {
        Self { value: None, stamp }
    }

    pub fn value(&self) -> Option<&T> {
        self.value.as_ref()
    }

    pub fn stamp(&self) -> &Stamp {
        &self.stamp
    }

    pub fn is_tombstone(&self) -> bool {
        self.value.is_none()
    }
}

impl<T: Ord> LwwRegister<T> {
    /// Total order over candidate states: stamp first, then the value itself
    /// as a deterministic tie-break for identical stamps.
    fn compare_candidate(&self, value: &Option<T>, stamp: &Stamp) -> Ordering {
        self.stamp.cmp(stamp).then_with(|| self.value.cmp(value))
    }

    fn apply(&mut self, value: Option<T>, stamp: Stamp) -> bool {
        if self.compare_candidate(&value, &stamp) == Ordering::Less {
            self.value = value;
            self.stamp = stamp;
            true
        } else {
            false
        }
    }

    /// Write `value` at `stamp`. Returns `true` if it won over the current
    /// state; a stale (or losing concurrent) write leaves the register
    /// unchanged and returns `false`.
    pub fn set(&mut self, value: T, stamp: Stamp) -> bool {
        self.apply(Some(value), stamp)
    }

    /// Delete at `stamp`, leaving a tombstone. Same winning rule as `set`.
    pub fn clear(&mut self, stamp: Stamp) -> bool {
        self.apply(None, stamp)
    }

    /// Merge another replica's state into this one. Commutative, associative
    /// and idempotent. Returns `true` if this register changed.
    pub fn merge(&mut self, other: &Self) -> bool
    where
        T: Clone,
    {
        self.apply(other.value.clone(), other.stamp.clone())
    }

    /// Non-mutating merge: returns the merged register.
    pub fn merged(&self, other: &Self) -> Self
    where
        T: Clone,
    {
        let mut out = self.clone();
        out.merge(other);
        out
    }
}

/// A map of LWW registers, one per key. Iteration over live entries is in
/// sorted key order (backed by a `BTreeMap`), so two converged replicas
/// enumerate identically.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LwwMap<K, V> {
    entries: BTreeMap<K, LwwRegister<V>>,
}

impl<K, V> Default for LwwMap<K, V> {
    fn default() -> Self {
        Self {
            entries: BTreeMap::new(),
        }
    }
}

impl<K: Ord, V> LwwMap<K, V> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Live value for `key`, or `None` if absent or deleted.
    pub fn get(&self, key: &K) -> Option<&V> {
        self.entries.get(key).and_then(|r| r.value())
    }

    pub fn contains_key(&self, key: &K) -> bool {
        self.get(key).is_some()
    }

    /// Number of live (non-tombstone) entries.
    pub fn len(&self) -> usize {
        self.entries.values().filter(|r| !r.is_tombstone()).count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Live entries in sorted key order.
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.entries
            .iter()
            .filter_map(|(k, r)| r.value().map(|v| (k, v)))
    }
}

impl<K: Ord, V: Ord> LwwMap<K, V> {
    /// Write `value` for `key` at `stamp`. Returns `true` if it won.
    pub fn set(&mut self, key: K, value: V, stamp: Stamp) -> bool {
        match self.entries.get_mut(&key) {
            Some(register) => register.set(value, stamp),
            None => {
                self.entries.insert(key, LwwRegister::new(value, stamp));
                true
            }
        }
    }

    /// Delete `key` at `stamp`. Removing an absent key still records a
    /// tombstone, so an older concurrent `set` merged later cannot create
    /// the key. Returns `true` if the stored state changed.
    pub fn remove(&mut self, key: K, stamp: Stamp) -> bool {
        match self.entries.get_mut(&key) {
            Some(register) => register.clear(stamp),
            None => {
                self.entries.insert(key, LwwRegister::tombstone(stamp));
                true
            }
        }
    }

    /// Merge another replica's map into this one, key by key. Returns how
    /// many keys changed. Commutative, associative and idempotent.
    pub fn merge(&mut self, other: &Self) -> usize
    where
        K: Clone,
        V: Clone,
    {
        let mut changed = 0;
        for (key, register) in &other.entries {
            match self.entries.get_mut(key) {
                Some(existing) => {
                    if existing.merge(register) {
                        changed += 1;
                    }
                }
                None => {
                    self.entries.insert(key.clone(), register.clone());
                    changed += 1;
                }
            }
        }
        changed
    }

    /// Non-mutating merge: returns the merged map.
    pub fn merged(&self, other: &Self) -> Self
    where
        K: Clone,
        V: Clone,
    {
        let mut out = self.clone();
        out.merge(other);
        out
    }
}

// ---------------------------------------------------------------------------
// 2. AI / physical policy gate (deny by default)
// ---------------------------------------------------------------------------

/// The class of action being gated. Rules match a kind exactly: an AI rule
/// never authorises a physical action and vice versa.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActionKind {
    /// Running a model / generating content.
    AiInference,
    /// An AI invoking a tool or function.
    AiToolUse,
    /// Reading a physical sensor (camera, microphone, location, ...).
    PhysicalSensing,
    /// Causing a physical effect (actuator, relay, vehicle, ...).
    PhysicalActuation,
}

impl fmt::Display for ActionKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            ActionKind::AiInference => "ai-inference",
            ActionKind::AiToolUse => "ai-tool-use",
            ActionKind::PhysicalSensing => "physical-sensing",
            ActionKind::PhysicalActuation => "physical-actuation",
        };
        f.write_str(name)
    }
}

/// One action asking the gate for permission.
///
/// `capability` is an exact, case-sensitive name chosen by the caller (for
/// example `"summarize"` or `"door.unlock"`). `target` optionally narrows the
/// request to a specific object (a device id, file path, ...).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PolicyRequest {
    pub kind: ActionKind,
    pub capability: String,
    pub target: Option<String>,
}

impl PolicyRequest {
    pub fn new(kind: ActionKind, capability: impl Into<String>) -> Self {
        Self {
            kind,
            capability: capability.into(),
            target: None,
        }
    }

    pub fn with_target(mut self, target: impl Into<String>) -> Self {
        self.target = Some(target.into());
        self
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Effect {
    Allow,
    Deny,
}

/// One policy rule. Build with [`PolicyRule::allow`] / [`PolicyRule::deny`],
/// then optionally narrow with [`PolicyRule::with_target`] or mark an allow
/// rule as [`PolicyRule::requiring_confirmation`].
///
/// A capability of `"*"` matches any non-empty capability of the same kind;
/// any other capability matches exactly. A rule without a target matches any
/// target; a rule with a target matches only that exact target.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PolicyRule {
    kind: ActionKind,
    capability: String,
    target: Option<String>,
    effect: Effect,
    requires_confirmation: bool,
}

impl PolicyRule {
    pub fn allow(kind: ActionKind, capability: impl Into<String>) -> Self {
        Self {
            kind,
            capability: capability.into().trim().to_string(),
            target: None,
            effect: Effect::Allow,
            requires_confirmation: false,
        }
    }

    pub fn deny(kind: ActionKind, capability: impl Into<String>) -> Self {
        Self {
            kind,
            capability: capability.into().trim().to_string(),
            target: None,
            effect: Effect::Deny,
            requires_confirmation: false,
        }
    }

    pub fn with_target(mut self, target: impl Into<String>) -> Self {
        self.target = Some(target.into());
        self
    }

    /// Only meaningful on allow rules: a matching request is not allowed
    /// outright, it needs an explicit human confirmation first.
    pub fn requiring_confirmation(mut self) -> Self {
        self.requires_confirmation = true;
        self
    }

    fn matches(&self, request: &PolicyRequest) -> bool {
        if self.kind != request.kind {
            return false;
        }
        let capability = request.capability.trim();
        if capability.is_empty() || self.capability.trim().is_empty() {
            return false;
        }
        if self.capability != "*" && self.capability != capability {
            return false;
        }
        match &self.target {
            None => true,
            Some(target) => request.target.as_deref() == Some(target.as_str()),
        }
    }
}

/// Outcome of a policy evaluation. Only [`Decision::Allow`] authorises the
/// action; `NeedsConfirmation` is not an allow.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Decision {
    Allow,
    NeedsConfirmation(String),
    Deny(String),
}

impl Decision {
    pub fn is_allowed(&self) -> bool {
        matches!(self, Decision::Allow)
    }

    pub fn requires_confirmation(&self) -> bool {
        matches!(self, Decision::NeedsConfirmation(_))
    }
}

/// Deny-by-default policy gate.
///
/// Evaluation order is fail-closed and independent of rule insertion order:
/// any matching deny rule denies; otherwise a matching allow rule that
/// requires confirmation yields `NeedsConfirmation`; otherwise a matching
/// allow rule allows; otherwise (including an empty gate) the request is
/// denied.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PolicyGate {
    rules: Vec<PolicyRule>,
}

impl PolicyGate {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_rule(&mut self, rule: PolicyRule) -> &mut Self {
        self.rules.push(rule);
        self
    }

    pub fn rule_count(&self) -> usize {
        self.rules.len()
    }

    pub fn evaluate(&self, request: &PolicyRequest) -> Decision {
        if request.capability.trim().is_empty() {
            return Decision::Deny("empty capability".to_string());
        }
        let mut confirmation: Option<&PolicyRule> = None;
        let mut allowed = false;
        for rule in &self.rules {
            if !rule.matches(request) {
                continue;
            }
            match rule.effect {
                // Deny wins over every allow, wherever it appears.
                Effect::Deny => {
                    return Decision::Deny(format!(
                        "denied by rule for {} capability {:?}",
                        request.kind, rule.capability
                    ));
                }
                Effect::Allow => {
                    if rule.requires_confirmation {
                        confirmation = Some(rule);
                    } else {
                        allowed = true;
                    }
                }
            }
        }
        if let Some(rule) = confirmation {
            // Conservative: if any matching allow needs confirmation, ask,
            // even if another matching allow would permit it outright.
            return Decision::NeedsConfirmation(format!(
                "{} capability {:?} requires confirmation",
                request.kind, rule.capability
            ));
        }
        if allowed {
            Decision::Allow
        } else {
            Decision::Deny(format!(
                "no allow rule for {} capability {:?} (deny by default)",
                request.kind, request.capability
            ))
        }
    }
}

// ---------------------------------------------------------------------------
// 3. Offline bundle manifest (SHA-256, no dependencies)
// ---------------------------------------------------------------------------

/// SHA-256 digest of `data` as lowercase hex.
pub fn sha256_hex(data: &[u8]) -> String {
    to_hex(&sha256(data))
}

fn to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

/// Plain SHA-256 (FIPS 180-4), implemented here to keep this module
/// dependency-free. Verified against the standard test vectors in the unit
/// tests below.
fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(data.len() + 72);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, value) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(value);
        }
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BundleError {
    /// Path is not a safe relative bundle path (absolute, empty, contains
    /// `..`/`.`/empty components, backslashes or control characters).
    InvalidPath(String),
    DuplicatePath(String),
    /// Present in the manifest but not in the files given to `verify`.
    MissingEntry(String),
    /// Present in the files given to `verify` but not in the manifest.
    UnexpectedEntry(String),
    /// Same path, but size or content hash differs.
    ChangedEntry(String),
}

impl fmt::Display for BundleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BundleError::InvalidPath(p) => write!(f, "invalid bundle path: {p:?}"),
            BundleError::DuplicatePath(p) => write!(f, "duplicate bundle path: {p:?}"),
            BundleError::MissingEntry(p) => write!(f, "missing bundle entry: {p:?}"),
            BundleError::UnexpectedEntry(p) => write!(f, "unexpected bundle entry: {p:?}"),
            BundleError::ChangedEntry(p) => write!(f, "changed bundle entry: {p:?}"),
        }
    }
}

impl std::error::Error for BundleError {}

fn validate_bundle_path(path: &str) -> Result<(), BundleError> {
    let invalid = || BundleError::InvalidPath(path.to_string());
    if path.is_empty()
        || path.starts_with('/')
        || path.contains('\\')
        || path.contains(':')
        || path.chars().any(|c| c.is_control())
    {
        return Err(invalid());
    }
    for component in path.split('/') {
        if component.is_empty() || component == "." || component == ".." {
            return Err(invalid());
        }
    }
    Ok(())
}

/// One file in an offline bundle: relative path, size and content hash.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BundleEntry {
    path: String,
    size: u64,
    sha256: String,
}

impl BundleEntry {
    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn sha256(&self) -> &str {
        &self.sha256
    }
}

/// Manifest of an offline bundle: entries sorted by path, plus a single
/// manifest hash over a canonical encoding of every entry.
///
/// The canonical encoding is domain-separated
/// (`openwork-offline-bundle-v1`) and length-prefixes each path, so distinct
/// entry sets cannot collide by shifting bytes between fields. Input order
/// does not affect the manifest or its hash.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BundleManifest {
    entries: Vec<BundleEntry>,
}

impl BundleManifest {
    /// Build a manifest from `(path, contents)` pairs. Accepts borrowed or
    /// owned pairs, e.g. `Vec<(&str, &[u8])>` or `Vec<(String, Vec<u8>)>`.
    /// An empty bundle is allowed and hashes deterministically.
    pub fn from_files<I, P, B>(files: I) -> Result<Self, BundleError>
    where
        I: IntoIterator<Item = (P, B)>,
        P: AsRef<str>,
        B: AsRef<[u8]>,
    {
        let mut entries = Vec::new();
        for (path, contents) in files {
            let path = path.as_ref();
            validate_bundle_path(path)?;
            let contents = contents.as_ref();
            entries.push(BundleEntry {
                path: path.to_string(),
                size: contents.len() as u64,
                sha256: sha256_hex(contents),
            });
        }
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        for pair in entries.windows(2) {
            if pair[0].path == pair[1].path {
                return Err(BundleError::DuplicatePath(pair[0].path.clone()));
            }
        }
        Ok(Self { entries })
    }

    pub fn entries(&self) -> &[BundleEntry] {
        &self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// SHA-256 (hex) over the canonical encoding of all entries.
    pub fn manifest_hash(&self) -> String {
        let mut buf = Vec::new();
        buf.extend_from_slice(b"openwork-offline-bundle-v1\0");
        buf.extend_from_slice(&(self.entries.len() as u64).to_be_bytes());
        for entry in &self.entries {
            buf.extend_from_slice(&(entry.path.len() as u64).to_be_bytes());
            buf.extend_from_slice(entry.path.as_bytes());
            buf.extend_from_slice(&entry.size.to_be_bytes());
            buf.extend_from_slice(entry.sha256.as_bytes());
            buf.push(0);
        }
        sha256_hex(&buf)
    }

    /// Human-readable canonical form: one `<sha256>  <size>  <path>` line per
    /// entry, sorted by path, each line newline-terminated.
    pub fn to_canonical_text(&self) -> String {
        let mut out = String::new();
        for entry in &self.entries {
            out.push_str(&format!(
                "{}  {}  {}\n",
                entry.sha256, entry.size, entry.path
            ));
        }
        out
    }

    /// Check a set of files against this manifest. Fails on the first
    /// missing, unexpected or changed entry (in sorted path order).
    pub fn verify<I, P, B>(&self, files: I) -> Result<(), BundleError>
    where
        I: IntoIterator<Item = (P, B)>,
        P: AsRef<str>,
        B: AsRef<[u8]>,
    {
        let actual = Self::from_files(files)?;
        let mut expected = self.entries.iter().peekable();
        let mut found = actual.entries.iter().peekable();
        loop {
            match (expected.peek(), found.peek()) {
                (None, None) => return Ok(()),
                (Some(entry), None) => {
                    return Err(BundleError::MissingEntry(entry.path.clone()));
                }
                (None, Some(entry)) => {
                    return Err(BundleError::UnexpectedEntry(entry.path.clone()));
                }
                (Some(want), Some(got)) => match want.path.cmp(&got.path) {
                    Ordering::Less => {
                        return Err(BundleError::MissingEntry(want.path.clone()));
                    }
                    Ordering::Greater => {
                        return Err(BundleError::UnexpectedEntry(got.path.clone()));
                    }
                    Ordering::Equal => {
                        if want.size != got.size || want.sha256 != got.sha256 {
                            return Err(BundleError::ChangedEntry(want.path.clone()));
                        }
                        expected.next();
                        found.next();
                    }
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamp(counter: u64, replica: &str) -> Stamp {
        Stamp::new(counter, replica)
    }

    // -- LWW register -------------------------------------------------------

    #[test]
    fn lww_newer_write_wins_and_stale_write_is_ignored() {
        let mut register = LwwRegister::new("old", stamp(1, "a"));
        assert!(register.set("new", stamp(2, "a")));
        assert_eq!(register.value(), Some(&"new"));
        assert!(!register.set("stale", stamp(1, "z")));
        assert_eq!(register.value(), Some(&"new"));
    }

    #[test]
    fn lww_concurrent_writes_break_ties_by_replica() {
        let a = LwwRegister::new("from-a", stamp(5, "a"));
        let b = LwwRegister::new("from-b", stamp(5, "b"));
        assert_eq!(a.merged(&b).value(), Some(&"from-b"));
        assert_eq!(b.merged(&a).value(), Some(&"from-b"));
    }

    #[test]
    fn lww_identical_stamp_still_merges_deterministically() {
        // Same replica reusing a counter is a caller bug, but merge must not
        // depend on arrival order even then.
        let a = LwwRegister::new("apple", stamp(3, "a"));
        let b = LwwRegister::new("banana", stamp(3, "a"));
        assert_eq!(a.merged(&b), b.merged(&a));
        assert_eq!(a.merged(&b).value(), Some(&"banana"));
    }

    #[test]
    fn lww_tombstone_beats_older_value_but_not_newer() {
        let mut register = LwwRegister::new("value", stamp(1, "a"));
        assert!(register.clear(stamp(2, "a")));
        assert!(register.is_tombstone());
        // Older value arriving late cannot resurrect the entry.
        assert!(!register.merge(&LwwRegister::new("value", stamp(1, "a"))));
        assert_eq!(register.value(), None);
        // A genuinely newer write can.
        assert!(register.set("back", stamp(3, "a")));
        assert_eq!(register.value(), Some(&"back"));
    }

    // -- LWW map ------------------------------------------------------------

    #[test]
    fn lww_map_merge_is_commutative_and_idempotent() {
        let mut left = LwwMap::new();
        left.set("x".to_string(), 1, stamp(1, "a"));
        left.set("y".to_string(), 2, stamp(2, "a"));

        let mut right = LwwMap::new();
        right.set("x".to_string(), 10, stamp(3, "b"));
        right.set("z".to_string(), 3, stamp(1, "b"));

        let ab = left.merged(&right);
        let ba = right.merged(&left);
        assert_eq!(ab, ba);
        assert_eq!(ab.get(&"x".to_string()), Some(&10));
        assert_eq!(ab.get(&"y".to_string()), Some(&2));
        assert_eq!(ab.get(&"z".to_string()), Some(&3));
        assert_eq!(ab.len(), 3);

        let mut again = ab.clone();
        assert_eq!(again.merge(&right), 0);
        assert_eq!(again, ab);
    }

    #[test]
    fn lww_map_remove_of_absent_key_blocks_older_set() {
        let mut map: LwwMap<String, i32> = LwwMap::new();
        assert!(map.remove("ghost".to_string(), stamp(5, "a")));
        assert!(!map.set("ghost".to_string(), 1, stamp(4, "b")));
        assert!(!map.contains_key(&"ghost".to_string()));
        assert!(map.is_empty());
        assert!(map.set("ghost".to_string(), 2, stamp(6, "b")));
        assert_eq!(map.get(&"ghost".to_string()), Some(&2));
    }

    #[test]
    fn lww_map_iter_is_sorted_and_skips_tombstones() {
        let mut map = LwwMap::new();
        map.set("b".to_string(), 2, stamp(1, "a"));
        map.set("a".to_string(), 1, stamp(1, "a"));
        map.set("c".to_string(), 3, stamp(1, "a"));
        map.remove("c".to_string(), stamp(2, "a"));
        let live: Vec<(&String, &i32)> = map.iter().collect();
        assert_eq!(live.len(), 2);
        assert_eq!(live[0].0, "a");
        assert_eq!(live[1].0, "b");
    }

    // -- Policy gate --------------------------------------------------------

    #[test]
    fn policy_empty_gate_denies_everything() {
        let gate = PolicyGate::new();
        let decision = gate.evaluate(&PolicyRequest::new(ActionKind::AiInference, "summarize"));
        assert!(!decision.is_allowed());
        assert!(matches!(decision, Decision::Deny(_)));
    }

    #[test]
    fn policy_exact_allow_and_kind_isolation() {
        let mut gate = PolicyGate::new();
        gate.add_rule(PolicyRule::allow(ActionKind::AiInference, "summarize"));
        assert!(gate
            .evaluate(&PolicyRequest::new(ActionKind::AiInference, "summarize"))
            .is_allowed());
        // Same capability name, different kind: not authorised.
        assert!(!gate
            .evaluate(&PolicyRequest::new(
                ActionKind::PhysicalActuation,
                "summarize"
            ))
            .is_allowed());
        // Different capability: deny by default.
        assert!(!gate
            .evaluate(&PolicyRequest::new(ActionKind::AiInference, "translate"))
            .is_allowed());
    }

    #[test]
    fn policy_deny_overrides_allow_regardless_of_order() {
        for deny_first in [true, false] {
            let mut gate = PolicyGate::new();
            let allow = PolicyRule::allow(ActionKind::PhysicalActuation, "door.unlock");
            let deny = PolicyRule::deny(ActionKind::PhysicalActuation, "door.unlock");
            if deny_first {
                gate.add_rule(deny).add_rule(allow);
            } else {
                gate.add_rule(allow).add_rule(deny);
            }
            let decision = gate.evaluate(&PolicyRequest::new(
                ActionKind::PhysicalActuation,
                "door.unlock",
            ));
            assert!(
                matches!(decision, Decision::Deny(_)),
                "deny_first={deny_first}"
            );
        }
    }

    #[test]
    fn policy_target_narrows_rule() {
        let mut gate = PolicyGate::new();
        gate.add_rule(
            PolicyRule::allow(ActionKind::PhysicalSensing, "camera.read").with_target("front-door"),
        );
        assert!(gate
            .evaluate(
                &PolicyRequest::new(ActionKind::PhysicalSensing, "camera.read")
                    .with_target("front-door")
            )
            .is_allowed());
        assert!(!gate
            .evaluate(
                &PolicyRequest::new(ActionKind::PhysicalSensing, "camera.read")
                    .with_target("bedroom")
            )
            .is_allowed());
        // No target on the request does not satisfy a targeted rule.
        assert!(!gate
            .evaluate(&PolicyRequest::new(
                ActionKind::PhysicalSensing,
                "camera.read"
            ))
            .is_allowed());
    }

    #[test]
    fn policy_wildcard_and_confirmation() {
        let mut gate = PolicyGate::new();
        gate.add_rule(PolicyRule::allow(ActionKind::AiToolUse, "*"));
        gate.add_rule(
            PolicyRule::allow(ActionKind::PhysicalActuation, "motor.start")
                .requiring_confirmation(),
        );
        assert!(gate
            .evaluate(&PolicyRequest::new(ActionKind::AiToolUse, "anything"))
            .is_allowed());
        let decision = gate.evaluate(&PolicyRequest::new(
            ActionKind::PhysicalActuation,
            "motor.start",
        ));
        assert!(decision.requires_confirmation());
        assert!(!decision.is_allowed());
    }

    #[test]
    fn policy_empty_capability_is_denied_even_with_wildcard() {
        let mut gate = PolicyGate::new();
        gate.add_rule(PolicyRule::allow(ActionKind::AiInference, "*"));
        assert!(!gate
            .evaluate(&PolicyRequest::new(ActionKind::AiInference, "  "))
            .is_allowed());
    }

    // -- SHA-256 / bundle manifest ------------------------------------------

    #[test]
    fn sha256_matches_standard_test_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    fn sample_manifest() -> BundleManifest {
        BundleManifest::from_files([
            ("app/main.ow", b"print 1".as_slice()),
            ("assets/logo.txt", b"logo".as_slice()),
            ("README.md", b"hi".as_slice()),
        ])
        .unwrap()
    }

    #[test]
    fn bundle_manifest_is_order_independent_and_sorted() {
        let a = sample_manifest();
        let b = BundleManifest::from_files([
            ("README.md", b"hi".as_slice()),
            ("app/main.ow", b"print 1".as_slice()),
            ("assets/logo.txt", b"logo".as_slice()),
        ])
        .unwrap();
        assert_eq!(a, b);
        assert_eq!(a.manifest_hash(), b.manifest_hash());
        let paths: Vec<&str> = a.entries().iter().map(|e| e.path()).collect();
        assert_eq!(paths, ["README.md", "app/main.ow", "assets/logo.txt"]);
        assert_eq!(a.entries()[1].size(), 7);
        assert_eq!(a.entries()[1].sha256(), sha256_hex(b"print 1"));
    }

    #[test]
    fn bundle_manifest_hash_changes_with_content_or_path() {
        let base = sample_manifest();
        let changed_content = BundleManifest::from_files([
            ("app/main.ow", b"print 2".as_slice()),
            ("assets/logo.txt", b"logo".as_slice()),
            ("README.md", b"hi".as_slice()),
        ])
        .unwrap();
        let changed_path = BundleManifest::from_files([
            ("app/other.ow", b"print 1".as_slice()),
            ("assets/logo.txt", b"logo".as_slice()),
            ("README.md", b"hi".as_slice()),
        ])
        .unwrap();
        assert_ne!(base.manifest_hash(), changed_content.manifest_hash());
        assert_ne!(base.manifest_hash(), changed_path.manifest_hash());
    }

    #[test]
    fn bundle_rejects_invalid_and_duplicate_paths() {
        for bad in [
            "",
            "/abs.ow",
            "../escape.ow",
            "a/../b.ow",
            "a//b.ow",
            "a\\b.ow",
            "./a.ow",
            "C:/a.ow",
        ] {
            let result = BundleManifest::from_files([(bad, b"x".as_slice())]);
            assert!(
                matches!(result, Err(BundleError::InvalidPath(_))),
                "path {bad:?}"
            );
        }
        let duplicate =
            BundleManifest::from_files([("a.ow", b"1".as_slice()), ("a.ow", b"2".as_slice())]);
        assert!(matches!(duplicate, Err(BundleError::DuplicatePath(_))));
    }

    #[test]
    fn bundle_verify_detects_missing_unexpected_and_changed() {
        let manifest = sample_manifest();
        assert!(manifest
            .verify([
                ("app/main.ow", b"print 1".as_slice()),
                ("assets/logo.txt", b"logo".as_slice()),
                ("README.md", b"hi".as_slice()),
            ])
            .is_ok());

        let changed = manifest.verify([
            ("app/main.ow", b"print 9".as_slice()),
            ("assets/logo.txt", b"logo".as_slice()),
            ("README.md", b"hi".as_slice()),
        ]);
        assert!(matches!(changed, Err(BundleError::ChangedEntry(_))));

        let missing = manifest.verify([("README.md", b"hi".as_slice())]);
        assert!(matches!(missing, Err(BundleError::MissingEntry(_))));

        let unexpected = manifest.verify([
            ("app/main.ow", b"print 1".as_slice()),
            ("assets/logo.txt", b"logo".as_slice()),
            ("README.md", b"hi".as_slice()),
            ("extra.ow", b"x".as_slice()),
        ]);
        assert!(matches!(unexpected, Err(BundleError::UnexpectedEntry(_))));
    }

    #[test]
    fn bundle_canonical_text_and_empty_bundle() {
        let text = sample_manifest().to_canonical_text();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3);
        assert!(lines[0].ends_with("  2  README.md"));

        let empty = BundleManifest::from_files(Vec::<(String, Vec<u8>)>::new()).unwrap();
        assert!(empty.is_empty());
        assert_eq!(empty.to_canonical_text(), "");
        assert_eq!(empty.manifest_hash().len(), 64);
        assert!(empty.verify(Vec::<(String, Vec<u8>)>::new()).is_ok());
    }
}
