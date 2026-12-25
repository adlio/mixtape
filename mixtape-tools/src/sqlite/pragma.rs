//! Recognizing which PRAGMA statements are safe to run
//!
//! sqlparser can't parse common forms such as `PRAGMA table_info(users)`, so the
//! small grammar of PRAGMA is handled here.

/// Pragmas that report the structure of the one table passed to them
const TABLE_PRAGMAS: [&str; 4] = [
    "foreign_key_list",
    "index_list",
    "table_info",
    "table_xinfo",
];

/// Pragmas that report information about the whole database, an index or a table
const INSPECTION_PRAGMAS: [&str; 6] = [
    "foreign_key_check",
    "index_info",
    "index_xinfo",
    "integrity_check",
    "quick_check",
    "table_list",
];

/// Pragmas that report a setting, but change it when they are given a value
const SETTING_PRAGMAS: [&str; 27] = [
    "application_id",
    "auto_vacuum",
    "busy_timeout",
    "cache_size",
    "collation_list",
    "compile_options",
    "data_version",
    "database_list",
    "defer_foreign_keys",
    "encoding",
    "foreign_keys",
    "freelist_count",
    "function_list",
    "journal_mode",
    "journal_size_limit",
    "locking_mode",
    "max_page_count",
    "mmap_size",
    "module_list",
    "page_count",
    "page_size",
    "pragma_list",
    "schema_version",
    "secure_delete",
    "synchronous",
    "temp_store",
    "user_version",
];

/// The parts of `PRAGMA [schema.]name[(argument)]` or `PRAGMA [schema.]name = argument`
pub(crate) struct Pragma<'a> {
    schema: Option<&'a str>,
    /// In lowercase
    name: String,
    argument: Option<&'a str>,
}

impl<'a> Pragma<'a> {
    /// Split a statement that starts with the word PRAGMA. The parts aren't
    /// checked, so a name may contain anything, such as a comment.
    pub(crate) fn parse(sql: &'a str) -> Option<Self> {
        let sql = sql.trim();
        let (keyword, rest) = sql.split_once(char::is_whitespace)?;
        if !keyword.eq_ignore_ascii_case("pragma") {
            return None;
        }

        let rest = rest.trim_end_matches(';').trim();
        let (target, argument) = match rest.find(['(', '=']) {
            Some(index) => (&rest[..index], Some(&rest[index..])),
            None => (rest, None),
        };
        let (schema, name) = match target.split_once('.') {
            Some((schema, name)) => (Some(schema.trim()), name),
            None => (None, target),
        };
        Some(Self {
            schema,
            name: name.trim().to_ascii_lowercase(),
            argument,
        })
    }

    /// Whether this only reports information, and doesn't change a setting
    pub(crate) fn only_reports(&self) -> bool {
        let name = self.name.as_str();
        TABLE_PRAGMAS.contains(&name) || INSPECTION_PRAGMAS.contains(&name) || self.reads_setting()
    }

    /// Whether this only reports a setting, which says nothing about any table
    pub(crate) fn reads_setting(&self) -> bool {
        self.argument.is_none() && SETTING_PRAGMAS.contains(&self.name.as_str())
    }

    /// The only table this reports on, or `None` if it may report on others or
    /// its argument isn't a plain name.
    pub(crate) fn table(&self) -> Option<String> {
        if !TABLE_PRAGMAS.contains(&self.name.as_str()) {
            return None;
        }
        let argument = self.argument?;
        let argument = match argument.strip_prefix('=') {
            Some(value) => value,
            None => argument.strip_prefix('(')?.strip_suffix(')')?,
        }
        .trim();

        let quoted = [('\'', '\''), ('"', '"'), ('`', '`'), ('[', ']')]
            .into_iter()
            .find_map(|(open, close)| argument.strip_prefix(open)?.strip_suffix(close));
        let (table, is_name) = match quoted {
            Some(name) => (name, !name.contains(['\'', '"', '`', '[', ']'])),
            None => (
                argument,
                argument
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || !c.is_ascii()),
            ),
        };
        if table.is_empty() || !is_name {
            return None;
        }

        Some(match self.schema {
            Some(schema)
                if !schema.eq_ignore_ascii_case("main") && !schema.eq_ignore_ascii_case("temp") =>
            {
                format!("{schema}.{table}")
            }
            _ => table.to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_table() {
        for (sql, table) in [
            ("PRAGMA table_info(users)", Some("users")),
            ("pragma TABLE_INFO ( users ) ;", Some("users")),
            ("PRAGMA table_info = users", Some("users")),
            ("PRAGMA table_info('users')", Some("users")),
            ("PRAGMA index_list(\"order items\")", Some("order items")),
            ("PRAGMA main.table_info([users])", Some("users")),
            ("PRAGMA other.table_info(users)", Some("other.users")),
            ("PRAGMA table_info(/**/users)", None),
            ("PRAGMA table_info(users/**/)", None),
            ("PRAGMA table_info('us''ers')", None),
            ("PRAGMA table_info", None),
            ("PRAGMA index_info(by_name)", None),
            ("PRAGMA table_list", None),
        ] {
            let pragma = Pragma::parse(sql).unwrap();
            assert_eq!(pragma.table().as_deref(), table, "{sql}");
        }
    }

    #[test]
    fn test_only_reports() {
        for (sql, expected) in [
            ("PRAGMA table_info(users)", true),
            ("PRAGMA foreign_keys", true),
            ("PRAGMA main.user_version;", true),
            ("PRAGMA foreign_keys = OFF", false),
            ("PRAGMA foreign_keys(0)", false),
            ("PRAGMA optimize", false),
            ("PRAGMA /**/ foreign_keys", false),
        ] {
            assert_eq!(
                Pragma::parse(sql).unwrap().only_reports(),
                expected,
                "{sql}"
            );
        }
        assert!(Pragma::parse("SELECT 1").is_none());
        assert!(Pragma::parse("PRAGMA/**/foreign_keys = OFF").is_none());
    }
}
