//! Emoji by the names that GitHub has for them.

use std::collections::HashMap;
use std::sync::LazyLock;

/// Each with its names, in the order in which they are offered.
pub static ALL: LazyLock<Vec<(&str, &str)>> = LazyLock::new(|| {
    let lines = include_str!("../assets/emoji.txt").lines();
    let each = lines.filter_map(|line| line.split_once(' '));
    each.flat_map(|(sign, names)| names.split(' ').map(move |name| (name, sign)))
        .collect()
});

static BY_NAME: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| ALL.iter().copied().collect());

pub fn named(name: &str) -> Option<&'static str> {
    BY_NAME.get(name).copied()
}

pub fn in_name(c: char) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '+' | '-')
}

/// `:name:` at the start of a text: how long it is, and the emoji.
pub fn at_start(text: &str) -> Option<(usize, &'static str)> {
    let rest = text.strip_prefix(':')?;
    let len = rest.find(|c| !in_name(c))?;
    let sign = named(rest.get(..len).filter(|_| rest[len..].starts_with(':'))?)?;
    Some((len + 2, sign))
}
