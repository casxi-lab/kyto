//! The string fields of a TOML table, for the tables that the checks read.

use std::collections::BTreeMap;

use toml::{Table, Value};

/// The fields of a table that are still to be read, by key. The key of a field
/// in a table inside the table is joined with dots, such as `kicad.version`.
#[derive(Debug, Default)]
pub struct Fields(BTreeMap<String, String>);

impl Fields {
    /// The fields of `table`; every value must be a string that is not empty,
    /// or a table of such values that is not empty either.
    pub fn of(table: &Table) -> Result<Fields, String> {
        let mut fields = Fields::default();
        fields.add("", table)?;
        Ok(fields)
    }

    fn add(&mut self, prefix: &str, table: &Table) -> Result<(), String> {
        for (key, value) in table {
            let key = format!("{prefix}{key}");
            match value {
                Value::Table(inner) if !inner.is_empty() => {
                    self.add(&format!("{key}."), inner)?;
                }
                Value::String(text) if !text.trim().is_empty() => {
                    // A quoted key may hold a dot.
                    if self.0.contains_key(&key) {
                        return Err(format!("`{key}` is there twice"));
                    }
                    self.0.insert(key, text.clone());
                }
                _ => return Err(format!("`{key}` is not a string that holds text")),
            }
        }
        Ok(())
    }

    /// Takes the field `key`, which must be there.
    pub fn required(&mut self, key: &str) -> Result<String, String> {
        self.optional(key).ok_or_else(|| format!("has no `{key}`"))
    }

    /// Takes the field `key`, if it is there.
    pub fn optional(&mut self, key: &str) -> Option<String> {
        self.0.remove(key)
    }

    /// Fails when a field was not taken, because the table then holds a key
    /// that nothing reads.
    pub fn finish(self) -> Result<(), String> {
        match self.0.keys().next() {
            Some(key) => Err(format!("`{key}` is not a key of this table")),
            None => Ok(()),
        }
    }
}

/// Whether `text` is a SHA-256 digest in lower-case hexadecimal.
pub fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(text: &str) -> Result<Fields, String> {
        Fields::of(&text.parse().expect("the test text is TOML"))
    }

    #[test]
    fn takes_each_field_once_and_rejects_the_rest() {
        let mut read = fields("a = \"1\"\n[b]\nc = \"2\"\nd = \"3\"\n").unwrap();
        assert_eq!(read.required("a").as_deref(), Ok("1"));
        assert_eq!(read.required("b.c").as_deref(), Ok("2"));
        assert_eq!(read.optional("b.e"), None);
        assert_eq!(read.required("a"), Err("has no `a`".to_string()));
        assert_eq!(
            read.finish(),
            Err("`b.d` is not a key of this table".to_string())
        );
        assert!(fields("").unwrap().finish().is_ok());
    }

    #[test]
    fn rejects_values_that_hold_no_text() {
        for text in [
            "a = 1\n",
            "a = \" \"\n",
            "a = [\"1\"]\n",
            "[b]\na = true\n",
            "[b]\n",
        ] {
            let problem = fields(text).expect_err(text);
            assert!(problem.ends_with("is not a string that holds text"));
        }
        assert_eq!(
            fields("\"b.c\" = \"1\"\n[b]\nc = \"2\"\n").err(),
            Some("`b.c` is there twice".to_string())
        );
    }

    #[test]
    fn knows_a_digest() {
        assert!(is_sha256(&"0123456789abcdef".repeat(4)));
        assert!(!is_sha256(&"0123456789ABCDEF".repeat(4)));
        assert!(!is_sha256(&"0".repeat(63)));
        assert!(!is_sha256(""));
    }
}
