//! Pure semilattice merge primitives shared across synced entities (ADR 0005).
//!
//! Every synced row moves toward `load(main, other)` → pure Rust `merge(&mut self, &other)` →
//! `write_diff(conn, id, &old, &merged)`. Cross-row relational logic (twins, retired accounts,
//! FK remapping, category parent cycles, IBAN uniqueness, and receiver-side deletion guards)
//! stays outside these primitives in explicit lifecycle or post-merge passes.

/// A value paired with its millisecond edit stamp (`*_ms`).
///
/// Join rule: the strictly larger `ms` wins; on equal `ms`, the value with the strictly larger
/// tie-break rank wins. Callers must choose a **total, version-stable** rank key (explicit scalar,
/// tuple, or content UUID — never Rust struct field declaration order) so the join is commutative,
/// associative, and idempotent across app versions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stamped<T> {
    pub(crate) value: T,
    pub(crate) ms: i64,
}

impl<T> Stamped<T> {
    pub(crate) const fn new(value: T, ms: i64) -> Self {
        Self { value, ms }
    }
}

impl<T: Clone> Stamped<T> {
    /// Joins `other` into `self` using an explicit total, version-stable tie-break `rank`.
    pub(crate) fn merge_by<K: Ord>(&mut self, other: &Self, rank: impl Fn(&T) -> K) {
        if other.ms > self.ms || (other.ms == self.ms && rank(&other.value) > rank(&self.value)) {
            self.value.clone_from(&other.value);
            self.ms = other.ms;
        }
    }

    /// Joins `other` into `self` using an explicit total, version-stable comparator `cmp`
    /// (avoids cloning borrowed fields when breaking equal-stamp ties).
    pub(crate) fn merge_cmp(&mut self, other: &Self, cmp: impl Fn(&T, &T) -> std::cmp::Ordering) {
        if other.ms > self.ms
            || (other.ms == self.ms
                && cmp(&other.value, &self.value) == std::cmp::Ordering::Greater)
        {
            self.value.clone_from(&other.value);
            self.ms = other.ms;
        }
    }
}

impl<T: Clone + Ord> Stamped<T> {
    /// Joins `other` into `self` when `T`'s `Ord` is already a total, version-stable order
    /// (primitives, strings, tuples of primitives).
    pub(crate) fn merge(&mut self, other: &Self) {
        if other.ms > self.ms || (other.ms == self.ms && other.value > self.value) {
            self.value.clone_from(&other.value);
            self.ms = other.ms;
        }
    }
}

/// A synced edit where `None` represents an unstamped (`ms == 0`) local default that
/// never overrides another device's local default, while any stamped edit (`ms > 0`)
/// wins over defaults and joins via [`Stamped`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Edited<T>(pub(crate) Option<Stamped<T>>);

impl<T> Default for Edited<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T> Edited<T> {
    pub(crate) fn from_columns(value: T, ms: i64) -> Self {
        Self((ms > 0).then(|| Stamped::new(value, ms)))
    }

    pub(crate) fn as_ref(&self) -> Option<&Stamped<T>> {
        self.0.as_ref()
    }
}

impl<T: Clone> Edited<T> {
    pub(crate) fn merge_by<K: Ord>(&mut self, other: &Self, rank: impl Fn(&T) -> K) {
        match (&mut self.0, &other.0) {
            (Some(a), Some(b)) => a.merge_by(b, rank),
            (None, Some(b)) => self.0 = Some(b.clone()),
            (_, None) => {}
        }
    }
}

impl<T: Clone + Ord> Edited<T> {
    pub(crate) fn merge(&mut self, other: &Self) {
        match (&mut self.0, &other.0) {
            (Some(a), Some(b)) => a.merge(b),
            (None, Some(b)) => self.0 = Some(b.clone()),
            (_, None) => {}
        }
    }
}

/// Monotonic max-date join-semilattice for optional ISO `YYYY-MM-DD` dates
/// (e.g. `mandates.last_collected`). `Some` beats `None` and lexicographically later dates win.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct LaterDate(pub(crate) Option<String>);

#[allow(dead_code)] // used starting in PR 2.4 (`mandates/merge.rs`)
impl LaterDate {
    pub(crate) const fn new(date: Option<String>) -> Self {
        Self(date)
    }

    pub(crate) fn merge(&mut self, other: &Self) {
        if other.0 > self.0 {
            self.0.clone_from(&other.0);
        }
    }
}

/// Asserts that `join` obeys the join-semilattice laws (idempotence, commutativity, and
/// associativity across all 3-way groupings) for `(a, b, c)`.
#[cfg(test)]
pub(crate) fn assert_semilattice<T, F>(a: &T, b: &T, c: &T, join: F)
where
    T: Clone + PartialEq + std::fmt::Debug,
    F: Fn(&T, &T) -> T,
{
    // Idempotence
    assert_eq!(join(a, a), *a, "idempotence failed for a");
    assert_eq!(join(b, b), *b, "idempotence failed for b");
    assert_eq!(join(c, c), *c, "idempotence failed for c");

    // Commutativity
    let ab = join(a, b);
    let ba = join(b, a);
    assert_eq!(ab, ba, "commutativity failed for (a, b)");
    assert_eq!(join(&ab, &ab), ab, "idempotence failed for (a v b)");

    let ac = join(a, c);
    let ca = join(c, a);
    assert_eq!(ac, ca, "commutativity failed for (a, c)");

    let bc = join(b, c);
    let cb = join(c, b);
    assert_eq!(bc, cb, "commutativity failed for (b, c)");

    // Associativity across all groupings
    let ab_c = join(&ab, c);
    let a_bc = join(a, &bc);
    let ac_b = join(&ac, b);
    let bc_a = join(&bc, a);
    assert_eq!(
        ab_c, a_bc,
        "associativity failed: (a v b) v c != a v (b v c)"
    );
    assert_eq!(
        ab_c, ac_b,
        "associativity failed: (a v b) v c != (a v c) v b"
    );
    assert_eq!(
        ab_c, bc_a,
        "associativity failed: (a v b) v c != (b v c) v a"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn join_stamped<T: Clone + Ord>(a: &Stamped<T>, b: &Stamped<T>) -> Stamped<T> {
        let mut out = a.clone();
        out.merge(b);
        out
    }

    #[test]
    fn stamped_primitive_is_a_semilattice() {
        let a = Stamped::new("alpha".to_string(), 100);
        let b = Stamped::new("beta".to_string(), 100);
        let c = Stamped::new("gamma".to_string(), 200);
        assert_semilattice(&a, &b, &c, join_stamped);

        // Zero and negative sentinel stamps (e.g. Advanzia -1)
        let neg = Stamped::new("copied".to_string(), -1);
        let zero = Stamped::new(String::new(), 0);
        let edited = Stamped::new("user".to_string(), 50);
        assert_semilattice(&neg, &zero, &edited, join_stamped);
    }

    #[test]
    fn stamped_custom_rank_is_a_semilattice() {
        let join = |a: &Stamped<String>, b: &Stamped<String>| {
            let mut out = a.clone();
            out.merge_by(b, |s| (s.chars().count(), s.clone()));
            out
        };
        let a = Stamped::new("hi".to_string(), 10);
        let b = Stamped::new("longer".to_string(), 10);
        let c = Stamped::new("zzz".to_string(), 10);
        assert_semilattice(&a, &b, &c, join);
        assert_eq!(join(&a, &b).value, "longer");
        assert_eq!(join(&b, &c).value, "longer");
    }

    #[test]
    fn edited_is_a_semilattice() {
        let join = |a: &Edited<String>, b: &Edited<String>| {
            let mut out = a.clone();
            out.merge(b);
            out
        };
        let default = Edited::from_columns("local-default".to_string(), 0);
        let edit_a = Edited::from_columns("alpha".to_string(), 100);
        let edit_b = Edited::from_columns("beta".to_string(), 100);
        assert_semilattice(&default, &edit_a, &edit_b, join);
        assert_eq!(join(&default, &edit_a), edit_a);
        assert_eq!(join(&edit_a, &edit_b), edit_b);
    }

    #[test]
    fn later_date_is_a_semilattice() {
        let join = |a: &LaterDate, b: &LaterDate| {
            let mut out = a.clone();
            out.merge(b);
            out
        };
        let a = LaterDate::new(None);
        let b = LaterDate::new(Some("2025-06-01".into()));
        let c = LaterDate::new(Some("2026-01-15".into()));
        assert_semilattice(&a, &b, &c, join);
        assert_eq!(join(&a, &b).0.as_deref(), Some("2025-06-01"));
        assert_eq!(join(&b, &c).0.as_deref(), Some("2026-01-15"));
    }
}
