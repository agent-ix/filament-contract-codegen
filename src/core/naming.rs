//! Bounded readable name components, unique names and symbol derivation shared by every
//! generator (AD-004 step 2d-0).
//!
//! This module is `core/naming.rs`: it depends on no generator, strategy, evidence or Kani module.

use std::collections::BTreeMap;

/// `value` as a readable snake-case name component of at most 24 characters.
pub(crate) fn bounded_readable_component(value: &str) -> String {
    readable_name_component(value, 24)
}

/// `value` lowercased, each run of non-alphanumeric bytes as one `_`, cut to at most `limit`
/// characters, with no leading or trailing `_`, so joining components with `_` never yields the
/// `__` that Rust's `non_snake_case` lint rejects. An empty result is `x`.
pub(crate) fn readable_name_component(value: &str, limit: usize) -> String {
    let mut result = String::with_capacity(value.len().min(limit));
    for byte in value.bytes() {
        if result.len() >= limit {
            break;
        }
        if byte.is_ascii_alphanumeric() {
            result.push(char::from(byte.to_ascii_lowercase()));
        } else if !result.is_empty() && !result.ends_with('_') {
            result.push('_');
        }
    }
    let trimmed = result.trim_end_matches('_');
    if trimmed.is_empty() {
        "x".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// The final names of the items one generation emits side by side. Each item offers a readable
/// `stem` and its full identity `key`. A stem held by one item is that item's name. Items sharing a
/// stem are named `{stem}_{ordinal}`, numbered from 1 in ascending `key` order, so a name depends on
/// the item and on which siblings share its stem, never on request order. Suffixing repeats until
/// every name is distinct, since a suffixed name can meet another item's stem.
pub(crate) fn unique_names<K: Ord>(items: Vec<(String, K)>) -> Vec<String> {
    let (mut names, keys): (Vec<String>, Vec<K>) = items.into_iter().unzip();
    loop {
        let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (index, name) in names.iter().enumerate() {
            groups.entry(name.clone()).or_default().push(index);
        }
        if groups.values().all(|group| group.len() == 1) {
            return names;
        }
        for (stem, mut group) in groups {
            if group.len() > 1 {
                group.sort_by(|left, right| keys[*left].cmp(&keys[*right]).then(left.cmp(right)));
                for (ordinal, index) in group.into_iter().enumerate() {
                    names[index] = format!("{stem}_{}", ordinal + 1);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::unique_names;
    use ix_trace_rs::trace;

    /// Items sharing a stem are numbered in key order, whatever order they arrive in; an item
    /// with a stem of its own keeps it.
    #[trace("FR-022-AC-9", "TC-033")]
    #[test]
    fn equal_stems_take_ordinals_in_key_order_not_arrival_order() {
        let forward = unique_names(vec![
            ("oracle_add".to_owned(), "node-a"),
            ("oracle_sub".to_owned(), "node-b"),
            ("oracle_add".to_owned(), "node-c"),
        ]);
        let reversed = unique_names(vec![
            ("oracle_add".to_owned(), "node-c"),
            ("oracle_sub".to_owned(), "node-b"),
            ("oracle_add".to_owned(), "node-a"),
        ]);
        assert_eq!(forward, ["oracle_add_1", "oracle_sub", "oracle_add_2"]);
        assert_eq!(reversed, ["oracle_add_2", "oracle_sub", "oracle_add_1"]);
    }

    /// A suffixed name that meets another item's own stem is suffixed again, so every name is
    /// distinct.
    #[trace("FR-022-AC-9", "TC-033")]
    #[test]
    fn a_suffixed_name_meeting_another_stem_is_disambiguated_again() {
        let names = unique_names(vec![
            ("x".to_owned(), 1),
            ("x".to_owned(), 2),
            ("x_1".to_owned(), 3),
        ]);
        assert_eq!(names, ["x_1_1", "x_2", "x_1_2"]);
    }
}
