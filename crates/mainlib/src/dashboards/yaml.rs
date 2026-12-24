//! Reads YAML into a tree in which every part knows its line, so mistakes can name it and
//! `rewrite.rs` can find the text of each tile.

use std::fmt;

use serde::{
    Deserialize, Deserializer,
    de::{MapAccess, SeqAccess, Visitor},
};
use serde_json::{Number, Value};
use serde_saphyr::Spanned;

/// What is wrong with a file. `line` counts from 1, and is 0 if the text came from the page.
#[derive(Clone, Debug, PartialEq, serde::Serialize, Deserialize)]
pub struct Mistake {
    pub line: usize,
    pub text: String,
}

impl Mistake {
    pub fn new(line: usize, text: impl Into<String>) -> Self {
        let text = text.into();
        Self { line, text }
    }
}

impl fmt::Display for Mistake {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self.line {
            0 => write!(f, "{}", self.text),
            line => write!(f, "Line {line}: {}", self.text),
        }
    }
}

/// One value and where it starts. Lines and columns count from 1.
#[derive(Clone, Debug)]
pub struct Item {
    pub line: usize,
    pub column: usize,
    pub data: Data,
}

#[derive(Clone, Debug)]
pub enum Data {
    /// Text, a number, true, false or nothing.
    Plain(Value),
    List(Vec<Item>),
    Map(Vec<(Key, Item)>),
}

#[derive(Clone, Debug)]
pub struct Key {
    pub name: String,
    pub line: usize,
    pub column: usize,
}

impl Item {
    /// The same tree for a value that did not come from a file.
    pub fn from_json(value: &Value) -> Self {
        let data = match value {
            Value::Array(list) => Data::List(list.iter().map(Self::from_json).collect()),
            Value::Object(map) => Data::Map(
                map.iter()
                    .map(|(name, value)| (Key::unplaced(name), Self::from_json(value)))
                    .collect(),
            ),
            plain => Data::Plain(plain.clone()),
        };
        Self {
            line: 0,
            column: 0,
            data,
        }
    }

    pub fn is_empty(&self) -> bool {
        match &self.data {
            Data::Plain(value) => value.is_null(),
            Data::List(list) => list.is_empty(),
            Data::Map(map) => map.is_empty(),
        }
    }
}

impl Key {
    fn unplaced(name: &str) -> Self {
        Self {
            name: name.to_string(),
            line: 0,
            column: 0,
        }
    }
}

impl<'de> Deserialize<'de> for Data {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Any;
        impl<'de> Visitor<'de> for Any {
            type Value = Data;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a value")
            }
            fn visit_bool<E>(self, value: bool) -> Result<Data, E> {
                Ok(Data::Plain(value.into()))
            }
            fn visit_i64<E>(self, value: i64) -> Result<Data, E> {
                Ok(Data::Plain(value.into()))
            }
            fn visit_u64<E>(self, value: u64) -> Result<Data, E> {
                Ok(Data::Plain(value.into()))
            }
            fn visit_f64<E>(self, value: f64) -> Result<Data, E> {
                let number = Number::from_f64(value).map_or(Value::Null, Value::Number);
                Ok(Data::Plain(number))
            }
            fn visit_str<E>(self, value: &str) -> Result<Data, E> {
                Ok(Data::Plain(value.into()))
            }
            fn visit_unit<E>(self) -> Result<Data, E> {
                Ok(Data::Plain(Value::Null))
            }
            fn visit_none<E>(self) -> Result<Data, E> {
                Ok(Data::Plain(Value::Null))
            }
            fn visit_some<D: Deserializer<'de>>(self, inner: D) -> Result<Data, D::Error> {
                Data::deserialize(inner)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Data, A::Error> {
                let mut list = Vec::new();
                while let Some(item) = seq.next_element::<Spanned<Data>>()? {
                    list.push(placed(item));
                }
                Ok(Data::List(list))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Data, A::Error> {
                let mut entries = Vec::new();
                while let Some(key) = map.next_key::<Spanned<String>>()? {
                    let (line, column) = place(&key);
                    let name = key.value;
                    let item = placed(map.next_value::<Spanned<Data>>()?);
                    entries.push((Key { name, line, column }, item));
                }
                Ok(Data::Map(entries))
            }
        }
        deserializer.deserialize_any(Any)
    }
}

fn place<T>(spanned: &Spanned<T>) -> (usize, usize) {
    let at = spanned.referenced;
    (at.line() as usize, at.column() as usize)
}

fn placed(spanned: Spanned<Data>) -> Item {
    let (line, column) = place(&spanned);
    Item {
        line,
        column,
        data: spanned.value,
    }
}

/// Reads YAML text. The library itself refuses files that repeat a name, and files built to
/// use up memory.
pub fn read(text: &str) -> Result<Item, Mistake> {
    if text.trim().is_empty() {
        return Err(Mistake::new(1, "this file is empty"));
    }
    serde_saphyr::from_str::<Spanned<Data>>(text)
        .map(placed)
        .map_err(|error| {
            let error = error.without_snippet();
            let line = error.location().map_or(1, |at| at.line() as usize);
            let text = error.to_string();
            let text = text.lines().next().unwrap_or_default().trim();
            Mistake::new(line, text)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_knows_its_place() {
        let text = "name: A # c\nlayout:\n  rows:\n    - type: stat\n      size: 2.5\n    - {type: chart, metrics: [cpu]}\n";
        let Data::Map(top) = read(text).unwrap().data else {
            panic!()
        };
        assert_eq!((top[1].0.line, top[1].0.column), (2, 1));
        let Data::Map(layout) = &top[1].1.data else {
            panic!()
        };
        assert_eq!((top[1].1.line, top[1].1.column), (3, 3));
        let Data::List(rows) = &layout[0].1.data else {
            panic!()
        };
        assert_eq!((rows[0].line, rows[0].column), (4, 7));
        assert_eq!((rows[1].line, rows[1].column), (6, 7));
        let Data::Map(tile) = &rows[0].data else {
            panic!()
        };
        assert!(matches!(&tile[1].1.data, Data::Plain(v) if *v == 2.5));
    }

    #[test]
    fn mistakes_have_a_line() {
        for (text, line) in [
            ("", 1),
            ("a: 1\nb: [\n", 2),
            ("a: 1\na: 2\n", 2),
            ("a: 1\n\tb: 2\n", 2),
            ("a: 'x\n", 1),
        ] {
            let mistake = read(text).unwrap_err();
            assert!(mistake.line.abs_diff(line) <= 1, "{text:?}: {mistake}");
            assert!(!mistake.text.contains('\n'));
        }
    }

    #[test]
    fn files_built_to_use_up_memory_are_refused() {
        let mut bomb = "a0: &a0 [x, x, x, x, x, x, x, x, x, x]\n".to_string();
        for i in 1..12 {
            let previous = format!("*a{}, ", i - 1).repeat(10);
            bomb += &format!("a{i}: &a{i} [{previous}]\n");
        }
        assert!(read(&bomb).is_err());
        assert!(read(&format!("a: {}", "[".repeat(5000))).is_err());
    }
}
