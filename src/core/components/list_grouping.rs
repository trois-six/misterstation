//! The groups and the order of a list's entries, shared by the image grids
//! and the text lists (Batocera's `ListGrouping.h`, upstream 03b7455a,
//! dcb152c7 and 01b525d3): what a theme's `groupBy`, `sortBy` and their kin
//! ask for ([`ListGrouping`]), and the order it gives ([`arrange`]): the
//! groups in alphabetical order between the pinned ones, `sortBy` within
//! each group, then the order the entries were added in.
//!
//! Batocera bug fixed: numbers were compared as numbers and anything else
//! as text, pair by pair, which is no order when a property mixes both
//! (`1e3` > `2` > `1f` > `1e3`; `std::stable_sort` is then undefined, and
//! Rust's sort may panic). The values are compared as numbers only when
//! they all are.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::Arc;

use crate::core::theme_data::{Binding, BindingSource, BoundValue, ThemeElement};
use crate::core::utils::string_util;

/// What an entry is grouped by.
#[derive(Debug, Clone, PartialEq)]
pub enum EntryValue {
    /// A property of the entry (`genre`).
    Property(String),
    /// A binding or an expression (`{game:releasedate}`...).
    Bound(Arc<Binding>),
}

/// The groups and the order a `textlist` or an `imagegrid` asks for.
#[derive(Debug, Clone, Default)]
pub struct ListGrouping {
    /// `mGroupBy`.
    pub group_by: Option<EntryValue>,
    /// `mSortBy`: a property, empty without a sort.
    pub sort_by: String,
    pub rules: OrderRules,
    /// Pixels: the headers' height and the space above every group but
    /// the first.
    pub header_height: f32,
    pub spacing: f32,
}

impl ListGrouping {
    #[must_use]
    pub fn from_element(elem: &ThemeElement, screen_height: f32) -> Self {
        // same convention as the margin: a part of the screen below 1
        let height = |name: &str| {
            let v = if elem.has(name) {
                elem.get_float(name)
            } else {
                0.0
            };
            if v.abs() < 1.0 { v * screen_height } else { v }
        };
        let labels = |name: &str| {
            string_util::split_entries(text(elem, name), ';', true)
                .map(str::to_owned)
                .collect()
        };
        Self {
            group_by: Self::group_by(elem),
            sort_by: text(elem, "sortBy").to_owned(),
            rules: OrderRules {
                at_start: labels("groupsAtStart"),
                at_end: labels("groupsAtEnd"),
                descending: elem.has("sortDescending") && elem.get_bool("sortDescending"),
            },
            header_height: height("groupHeight"),
            spacing: height("groupSpacing"),
        }
    }

    /// The `groupBy` of `elem`.
    #[must_use]
    pub fn group_by(elem: &ThemeElement) -> Option<EntryValue> {
        // (a plain value written later drops the binding)
        if let Some(binding) = elem.binding("groupBy") {
            return Some(EntryValue::Bound(binding.clone()));
        }
        let property = text(elem, "groupBy");
        (!property.is_empty()).then(|| EntryValue::Property(property.to_owned()))
    }
}

fn text<'a>(elem: &'a ThemeElement, name: &str) -> &'a str {
    if elem.has(name) {
        elem.get_string(name)
    } else {
        ""
    }
}

/// `class GroupBinding`: what a `<groupTemplate>` binds.
pub struct GroupBinding<'a> {
    pub label: &'a str,
    pub count: i32,
}

impl BindingSource for GroupBinding<'_> {
    fn get(&self, namespace: &str, path: &str) -> Option<BoundValue> {
        match (namespace, path) {
            ("group", "name") => Some(BoundValue::Str(self.label.to_owned())),
            ("group", "count") => Some(BoundValue::Int(self.count.into())),
            _ => None,
        }
    }
}

/// `mGroupsAtStart`, `mGroupsAtEnd` and `mSortDescending`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OrderRules {
    pub at_start: Vec<String>,
    pub at_end: Vec<String>,
    pub descending: bool,
}

/// The entries in their new order (their current indexes). `groups`: the
/// group of each entry, empty without groups; `values`: its `sortBy`
/// value, empty without a sort; `source`: its rank among the added ones.
#[must_use]
pub fn arrange(
    groups: &[String],
    values: &[String],
    source: &[u32],
    rules: &OrderRules,
) -> Vec<usize> {
    let ranks = group_ranks(groups, rules);
    let numbers = numbers(values);
    let mut order: Vec<usize> = (0..source.len()).collect();
    order.sort_by(|&a, &b| {
        let by_group = || {
            if ranks.is_empty() {
                Ordering::Equal
            } else {
                ranks[a].cmp(&ranks[b])
            }
        };
        let by_value = || {
            if values.is_empty() {
                Ordering::Equal
            } else {
                let (va, vb) = (&values[a], &values[b]);
                // missing values last, regardless of direction
                let missing = va.is_empty().cmp(&vb.is_empty());
                let by_value = match &numbers {
                    Some(n) => n[a].total_cmp(&n[b]),
                    None => natural(va, vb),
                };
                missing.then(if rules.descending {
                    by_value.reverse()
                } else {
                    by_value
                })
            }
        };
        by_group()
            .then_with(by_value)
            .then_with(|| source[a].cmp(&source[b]))
    });
    order
}

/// The rank of each entry's group. A label pinned at both ends stays at
/// the start.
fn group_ranks(groups: &[String], rules: &OrderRules) -> Vec<usize> {
    let pin = |label: &str| {
        let find = |pins: &[String]| pins.iter().position(|p| p.eq_ignore_ascii_case(label));
        match (find(&rules.at_start), find(&rules.at_end)) {
            (Some(i), _) => (0, i),
            (None, None) => (1, 0),
            (None, Some(i)) => (2, i),
        }
    };
    let mut ranks: HashMap<&str, usize> = groups.iter().map(|g| (g.as_str(), 0)).collect();
    let mut distinct: Vec<(&str, (i32, usize))> = ranks.keys().map(|g| (*g, pin(g))).collect();
    distinct.sort_by(|(a, pin_a), (b, pin_b)| pin_a.cmp(pin_b).then_with(|| ignoring_case(a, b)));
    for (rank, (label, _)) in distinct.iter().enumerate() {
        ranks.insert(label, rank);
    }
    groups.iter().map(|g| ranks[g.as_str()]).collect()
}

/// Alphabetical, ignoring the case of ASCII letters; binary order on ties.
fn ignoring_case(a: &str, b: &str) -> Ordering {
    let upper = |s: &str| {
        s.bytes()
            .map(|c| c.to_ascii_uppercase())
            .collect::<Vec<_>>()
    };
    upper(a).cmp(&upper(b)).then_with(|| a.cmp(b))
}

/// The values as numbers (0 for a missing one), `None` unless every value
/// is one.
fn numbers(values: &[String]) -> Option<Vec<f64>> {
    values
        .iter()
        .map(|v| {
            if v.is_empty() {
                return Some(0.0);
            }
            let starts = v.starts_with(|c: char| c.is_ascii_digit() || "-+.".contains(c));
            // (+ 0.0: -0 is 0)
            let number = v.parse::<f64>().ok().map(|n| n + 0.0);
            number.filter(|n| starts && n.is_finite())
        })
        .collect()
}

/// `compareImageGridNatural`: "Game 2" < "Game 10", ignoring the case of
/// ASCII letters.
fn natural(a: &str, b: &str) -> Ordering {
    /// The digits `s` starts with, without their leading zeros, and the
    /// rest.
    fn digits(s: &[u8]) -> (&[u8], &[u8]) {
        let end = s.iter().take_while(|c| c.is_ascii_digit()).count();
        let zeros = s[..end].iter().take_while(|c| **c == b'0').count();
        (&s[zeros..end], &s[end..])
    }

    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    while let (Some(ca), Some(cb)) = (a.first(), b.first()) {
        let order = if ca.is_ascii_digit() && cb.is_ascii_digit() {
            let ((na, rest_a), (nb, rest_b)) = (digits(a), digits(b));
            (a, b) = (rest_a, rest_b);
            na.len().cmp(&nb.len()).then_with(|| na.cmp(nb))
        } else {
            (a, b) = (&a[1..], &b[1..]);
            ca.to_ascii_uppercase().cmp(&cb.to_ascii_uppercase())
        };
        if order.is_ne() {
            return order;
        }
    }
    a.len().min(1).cmp(&b.len().min(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| (*v).to_owned()).collect()
    }

    fn sorted(values: &[&str], descending: bool) -> Vec<String> {
        let values = strings(values);
        let source: Vec<u32> = (0..).take(values.len()).collect();
        let rules = OrderRules {
            descending,
            ..OrderRules::default()
        };
        arrange(&[], &values, &source, &rules)
            .into_iter()
            .map(|i| values[i].clone())
            .collect()
    }

    #[test]
    fn values_sort_naturally_with_the_missing_ones_last() {
        assert_eq!(
            sorted(&["Game 10", "", "game 2", "Game 02b", "Alpha"], false),
            ["Alpha", "game 2", "Game 02b", "Game 10", ""]
        );
        assert_eq!(
            sorted(&["Game 10", "", "game 2", "Alpha"], true),
            ["Game 10", "game 2", "Alpha", ""]
        );
        // numbers as numbers
        assert_eq!(
            sorted(&["10", "9.5", "-3", "", "0.800000"], false),
            ["-3", "0.800000", "9.5", "10", ""]
        );
        // dates
        assert_eq!(
            sorted(&["20261107T095743", "", "19990101T000000"], true),
            ["20261107T095743", "19990101T000000", ""]
        );
        // numbers and texts mixed: all as text (see the module docs)
        assert_eq!(sorted(&["1e3", "2", "1f"], false), ["1e3", "1f", "2"]);
    }

    #[test]
    fn groups_are_alphabetical_between_the_pinned_ones() {
        let groups = strings(&[
            "sega",
            "Other",
            "Atari",
            "favorites",
            "Sega",
            "atari",
            "recent",
        ]);
        let rules = OrderRules {
            at_start: strings(&["Recent", "FAVORITES", "missing"]),
            at_end: strings(&["other", "recent"]),
            descending: false,
        };
        let source: Vec<u32> = (0..).take(groups.len()).collect();
        let order: Vec<&str> = arrange(&groups, &[], &source, &rules)
            .into_iter()
            .map(|i| groups[i].as_str())
            .collect();
        assert_eq!(
            order,
            [
                "recent",
                "favorites",
                "Atari",
                "atari",
                "Sega",
                "sega",
                "Other"
            ]
        );
    }

    #[test]
    fn ties_keep_the_order_the_entries_were_added_in() {
        // entries already moved by an earlier order
        let groups = strings(&["b", "a", "b", "a"]);
        let values = strings(&["1", "2", "1", "2"]);
        let order = arrange(&groups, &values, &[3, 1, 0, 2], &OrderRules::default());
        assert_eq!(order, [1, 3, 2, 0]);
    }
}
