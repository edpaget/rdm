//! Frontmatter values as data: what a value holds, with no type guessed for
//! a bare scalar, so whoever knows the field decides.

use std::collections::HashMap;

use super::adjusted;
use super::tree::{Node, NodeValue, Tree};
use crate::error::FrontmatterError;

/// How deep a value may nest: as deep as the typed reader follows one.
const MAX_DEPTH: usize = 64;

/// How many values one value may hold once its aliases are followed.
const MAX_VALUES: usize = 50_000;

/// A value of a frontmatter, its aliases followed.
///
/// A scalar keeps its text, so `1.10` and `0123` are read as they are
/// spelled; whether that text is a number is for whoever knows the field to
/// say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldValue {
    /// Nothing: an empty value, `~`, `null`, or one tagged `!!null`.
    Null,
    /// A scalar.
    Scalar {
        /// Its text, with quotes and block markers taken off.
        text: String,
        /// Whether it is a string whatever its text spells: it is quoted,
        /// a block scalar, or tagged `!!str`.
        quoted: bool,
    },
    /// A list.
    List(Vec<FieldValue>),
    /// A mapping: its entries, in the order they are written, no key twice.
    Map(Vec<(String, FieldValue)>),
}

/// The value of each top-level entry of `text`, the YAML between a
/// document's `---` delimiters, under its key, in file order; a repeated key
/// as often as it is written. Read through the same adjustments as the typed
/// reader, and nothing is read when the frontmatter is not a mapping.
///
/// A value that cannot be given as data is an error of its own, so the
/// others are still read: one that nests too deep, holds too many values
/// once its aliases are followed, refers to itself, or holds a mapping with
/// a repeated key or a key that is no scalar.
///
/// # Errors
///
/// Returns a [`FrontmatterError`] if `text` is not YAML.
///
/// # Examples
///
/// ```
/// use rdm_kernel::frontmatter::{FieldValue, read_values};
///
/// let values = read_values("version: 1.10\ntags: ['7', ~]\n").unwrap();
/// let scalar = |text: &str, quoted| FieldValue::Scalar { text: text.to_string(), quoted };
/// assert_eq!(values[0], ("version".to_string(), Ok(scalar("1.10", false))));
/// assert_eq!(
///     values[1].1,
///     Ok(FieldValue::List(vec![scalar("7", true), FieldValue::Null]))
/// );
/// ```
#[allow(clippy::type_complexity)]
pub fn read_values(
    text: &str,
) -> Result<Vec<(String, Result<FieldValue, FrontmatterError>)>, FrontmatterError> {
    let tree = Tree::read(&adjusted(text))?;
    let anchors = tree.anchors();
    let Some(top) = tree.top() else {
        return Ok(Vec::new());
    };
    Ok(top
        .entries
        .iter()
        .filter_map(|(key, value)| {
            let mut reader = Reader {
                anchors: &anchors,
                following: Vec::new(),
                values: 0,
            };
            let key = reader.key(key)?;
            Some((key, reader.value(value, 0)))
        })
        .collect())
}

/// Reads one top-level value.
struct Reader<'t> {
    anchors: &'t HashMap<usize, &'t Node>,
    /// The anchors whose nodes are being read, so an alias inside one of
    /// them is known to refer to itself.
    following: Vec<usize>,
    /// How many values were read.
    values: usize,
}

fn refused(problem: impl Into<String>) -> FrontmatterError {
    FrontmatterError::new(problem, None)
}

impl Reader<'_> {
    /// The text of `key`, or `None` when it is no scalar.
    fn key(&self, key: &Node) -> Option<String> {
        match &super::tree::resolved(key, self.anchors).value {
            NodeValue::Scalar { text, .. } => Some(text.clone()),
            _ => None,
        }
    }

    fn value(&mut self, node: &Node, depth: usize) -> Result<FieldValue, FrontmatterError> {
        self.values += 1;
        if self.values > MAX_VALUES {
            return Err(refused(format!(
                "it holds more than {MAX_VALUES} values once its aliases are followed"
            )));
        }
        if depth > MAX_DEPTH {
            return Err(refused(format!("it nests more than {MAX_DEPTH} deep")));
        }
        if node.anchor != 0 {
            self.following.push(node.anchor);
        }
        let value = match &node.value {
            NodeValue::Scalar { null: true, .. } => FieldValue::Null,
            NodeValue::Scalar { text, quoted, .. } => FieldValue::Scalar {
                text: text.clone(),
                quoted: *quoted,
            },
            NodeValue::Alias(id) => {
                if self.following.contains(id) {
                    return Err(refused("it refers to itself by alias"));
                }
                let Some(target) = self.anchors.get(id).copied() else {
                    return Err(refused("it refers to an anchor that is not there"));
                };
                self.value(target, depth)?
            }
            NodeValue::List(items) => FieldValue::List(
                items
                    .iter()
                    .map(|item| self.value(item, depth + 1))
                    .collect::<Result<_, _>>()?,
            ),
            NodeValue::Map(map) => {
                let mut entries: Vec<(String, FieldValue)> = Vec::with_capacity(map.entries.len());
                let mut seen = std::collections::HashSet::new();
                for (key, value) in &map.entries {
                    let key = self
                        .key(key)
                        .ok_or_else(|| refused("it has a key that is a list or a mapping"))?;
                    if !seen.insert(key.clone()) {
                        return Err(refused(format!("it has the key `{key}` twice")));
                    }
                    entries.push((key, self.value(value, depth + 1)?));
                }
                FieldValue::Map(entries)
            }
        };
        if node.anchor != 0 {
            self.following.pop();
        }
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Vec<(String, Result<FieldValue, FrontmatterError>)> {
        read_values(text).unwrap()
    }

    fn one(text: &str) -> Result<FieldValue, String> {
        let mut values = read(text);
        values.pop().unwrap().1.map_err(|err| err.to_string())
    }

    fn plain(text: &str) -> FieldValue {
        FieldValue::Scalar {
            text: text.to_string(),
            quoted: false,
        }
    }

    fn quoted(text: &str) -> FieldValue {
        FieldValue::Scalar {
            text: text.to_string(),
            quoted: true,
        }
    }

    #[test]
    fn a_scalar_keeps_its_text_and_whether_it_is_a_string() {
        for (written, value) in [
            ("1.10", plain("1.10")),
            ("yes", plain("yes")),
            ("true", plain("true")),
            ("'7'", quoted("7")),
            ("\"a\\nb\"", quoted("a\nb")),
            ("|-\n  one\n  two", quoted("one\ntwo")),
            ("!!str 7", quoted("7")),
            ("!!int 7", plain("7")),
            ("", FieldValue::Null),
            ("~", FieldValue::Null),
            ("'~'", quoted("~")),
            ("!!null x", FieldValue::Null),
        ] {
            assert_eq!(one(&format!("a: {written}\n")), Ok(value), "{written:?}");
        }
    }

    #[test]
    fn collections_are_read_in_order_with_aliases_followed() {
        assert_eq!(
            one("base: &b [x, y]\na: {z: *b, k: &s 7, l: [*s]}\n"),
            Ok(FieldValue::Map(vec![
                (
                    "z".to_string(),
                    FieldValue::List(vec![plain("x"), plain("y")])
                ),
                ("k".to_string(), plain("7")),
                ("l".to_string(), FieldValue::List(vec![plain("7")])),
            ]))
        );
    }

    #[test]
    fn a_repeated_top_level_key_is_given_twice() {
        let keys: Vec<String> = read("a: 1\nb: 2\na: 3\n")
            .into_iter()
            .map(|(key, _)| key)
            .collect();
        assert_eq!(keys, ["a", "b", "a"]);
    }

    #[test]
    fn what_cannot_be_data_is_an_error_of_its_own_value() {
        let doubling: String = (1..40)
            .map(|n| format!("- &a{n} [*a{}, *a{}]\n", n - 1, n - 1))
            .collect();
        let deep = format!("{}x{}", "[".repeat(30), "]".repeat(30));
        for (value, problem) in [
            ("{k: 1, k: 2}".to_string(), "`k` twice"),
            ("{[x]: 1}".to_string(), "a list or a mapping"),
            ("&a [*a]".to_string(), "refers to itself"),
            (format!("\n- &a0 x\n{doubling}"), "more than 50000 values"),
            (
                format!(
                    "\n- &d1 {deep}\n- &d2 {}\n- {}",
                    deep.replace('x', "*d1"),
                    deep.replace('x', "*d2")
                ),
                "nests more than 64 deep",
            ),
        ] {
            let values = read(&format!("bad: {value}\ngood: 1\n"));
            let problems = values[0].1.as_ref().unwrap_err().to_string();
            assert!(problems.contains(problem), "{value:?}: {problems}");
            assert_eq!(values[1], ("good".to_string(), Ok(plain("1"))));
        }
    }

    #[test]
    fn a_frontmatter_that_is_no_mapping_has_no_values() {
        assert_eq!(read("- a\n"), []);
        assert!(read_values("a: [\n").is_err());
    }
}
