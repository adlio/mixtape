//! SQL parsing utilities for table extraction
//!
//! This module provides functions to extract table names from SQL queries
//! and categorize them as read or write operations.
//!
//! Extraction walks the whole syntax tree with sqlparser's visitor instead of
//! matching the places a table can appear, so a table counts as read unless it
//! is recognized as the target of a write.

use sqlparser::ast::{
    AlterTableOperation, FromTable, ObjectName, ObjectNamePart, ObjectType, Query,
    RenameTableNameKind, Statement, TableFactor, TableObject, TableWithJoins, Visit, Visitor,
};
use sqlparser::dialect::SQLiteDialect;
use sqlparser::parser::Parser;
use std::collections::HashSet;
use std::ops::ControlFlow;

/// Categorize tables by operation type
#[derive(Debug, Default)]
pub struct TableOperations {
    /// Tables being read from, anywhere in the statement
    pub read: HashSet<String>,
    /// Tables being written to (INSERT, UPDATE, DELETE and DDL targets)
    pub write: HashSet<String>,
    /// Set when the statement may touch tables that can't be determined from
    /// its syntax. Such a statement must not run under table restrictions.
    pub unverifiable: Option<&'static str>,
}

/// Extract tables categorized by read/write operation
pub fn extract_table_operations(sql: &str) -> Result<TableOperations, String> {
    // sqlparser panics on some invalid input, such as `SELECT a MATCH`
    let statements = std::panic::catch_unwind(|| Parser::parse_sql(&SQLiteDialect {}, sql))
        .map_err(|_| "Failed to parse SQL".to_string())?
        .map_err(|e| format!("Failed to parse SQL: {}", e))?;

    let mut collector = TableCollector::default();
    let _ = statements.visit(&mut collector);
    Ok(collector.ops)
}

/// The table's name without quotes. The built-in `main` and `temp` schemas are
/// dropped; the name of an attached database is kept.
fn table_name(name: &ObjectName) -> String {
    let parts: Vec<&str> = name
        .0
        .iter()
        .filter_map(ObjectNamePart::as_ident)
        .map(|ident| ident.value.as_str())
        .collect();
    match parts.as_slice() {
        [schema, table]
            if schema.eq_ignore_ascii_case("main") || schema.eq_ignore_ascii_case("temp") =>
        {
            table.to_string()
        }
        parts => parts.join("."),
    }
}

#[derive(Default)]
struct TableCollector {
    ops: TableOperations,
    /// Addresses of the names that are only written to, so that visiting them
    /// doesn't count as a read. The tree is borrowed for the whole walk, so an
    /// address identifies one occurrence of a name.
    write_only: HashSet<*const ObjectName>,
    /// The names defined by the WITH clauses of the queries being visited,
    /// innermost last
    with_names: Vec<Vec<String>>,
}

impl TableCollector {
    fn write(&mut self, name: &ObjectName) {
        self.ops.write.insert(table_name(name));
        self.write_only.insert(name);
    }

    /// Whether a name refers to a WITH clause instead of a table. Like in SQLite,
    /// a clause can be used anywhere in its query, including in earlier clauses,
    /// and a name with a schema is always a table.
    fn is_with_name(&self, name: &ObjectName) -> bool {
        let [part] = name.0.as_slice() else {
            return false;
        };
        part.as_ident().is_some_and(|ident| {
            self.with_names
                .iter()
                .flatten()
                .any(|with_name| with_name.eq_ignore_ascii_case(&ident.value))
        })
    }

    fn read(&mut self, name: &ObjectName) {
        self.ops.read.insert(table_name(name));
    }

    /// Record the target of an INSERT, UPDATE or DELETE. RETURNING hands the
    /// target's rows back, so it makes the target a read as well.
    fn write_target(&mut self, name: &ObjectName, returning: bool) {
        self.write(name);
        if returning {
            self.read(name);
        }
    }

    fn write_target_table(&mut self, table: &TableWithJoins, returning: bool) {
        if let TableFactor::Table { name, .. } = &table.relation {
            self.write_target(name, returning);
        }
    }
}

impl Visitor for TableCollector {
    type Break = ();

    fn pre_visit_query(&mut self, query: &Query) -> ControlFlow<()> {
        let names = query.with.iter().flat_map(|with| &with.cte_tables);
        self.with_names
            .push(names.map(|cte| cte.alias.name.value.clone()).collect());
        ControlFlow::Continue(())
    }

    fn post_visit_query(&mut self, _query: &Query) -> ControlFlow<()> {
        self.with_names.pop();
        ControlFlow::Continue(())
    }

    fn pre_visit_relation(&mut self, relation: &ObjectName) -> ControlFlow<()> {
        if !self.write_only.contains(&std::ptr::from_ref(relation)) && !self.is_with_name(relation)
        {
            self.read(relation);
        }
        ControlFlow::Continue(())
    }

    // Called for nested statements too, such as the DELETE in `WITH ... DELETE`
    // and the statements in a trigger's body.
    fn pre_visit_statement(&mut self, statement: &Statement) -> ControlFlow<()> {
        match statement {
            Statement::Query(_) | Statement::Explain { .. } | Statement::Pragma { .. } => {}
            Statement::Insert(insert) => {
                if let TableObject::TableName(name) = &insert.table {
                    self.write_target(name, insert.returning.is_some());
                }
            }
            Statement::Update(update) => {
                self.write_target_table(&update.table, update.returning.is_some());
            }
            Statement::Delete(delete) => {
                let (FromTable::WithFromKeyword(tables) | FromTable::WithoutKeyword(tables)) =
                    &delete.from;
                for table in tables {
                    self.write_target_table(table, delete.returning.is_some());
                }
            }
            Statement::CreateTable(create) => self.write(&create.name),
            Statement::CreateView(create) => self.write(&create.name),
            Statement::CreateIndex(create) => self.write(&create.table_name),
            Statement::CreateTrigger(create) => {
                // A trigger's body can copy the table's rows elsewhere
                self.write(&create.table_name);
                self.read(&create.table_name);
            }
            Statement::AlterTable(alter) => {
                self.write(&alter.name);
                for operation in &alter.operations {
                    if let AlterTableOperation::RenameTable {
                        table_name: RenameTableNameKind::As(new) | RenameTableNameKind::To(new),
                    } = operation
                    {
                        // Under its new name the table may be readable
                        self.read(&alter.name);
                        self.write(new);
                    }
                }
            }
            Statement::Drop {
                object_type: ObjectType::Table | ObjectType::View,
                names,
                ..
            } => {
                for name in names {
                    self.write(name);
                }
            }
            Statement::CreateVirtualTable { name, .. } => {
                self.write(name);
                // The module's arguments can name other tables, as the
                // `content` option of FTS5 does
                self.ops.unverifiable = Some("CREATE VIRTUAL TABLE");
            }
            _ => self.ops.unverifiable = Some("this kind of statement"),
        }
        ControlFlow::Continue(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_simple_select() {
        let ops = extract_table_operations("SELECT * FROM users").unwrap();
        assert!(ops.read.contains("users"));
        assert_eq!(ops.read.len(), 1);
        assert!(ops.write.is_empty());
    }

    #[test]
    fn test_extract_join() {
        let ops =
            extract_table_operations("SELECT * FROM users u JOIN orders o ON u.id = o.user_id")
                .unwrap();
        assert!(ops.read.contains("users"));
        assert!(ops.read.contains("orders"));
        assert_eq!(ops.read.len(), 2);
        assert!(ops.write.is_empty());
    }

    #[test]
    fn test_extract_subquery() {
        let ops = extract_table_operations(
            "SELECT * FROM users WHERE id IN (SELECT user_id FROM active_sessions)",
        )
        .unwrap();
        assert!(ops.read.contains("users"));
        assert!(ops.read.contains("active_sessions"));
        assert_eq!(ops.read.len(), 2);
    }

    #[test]
    fn test_extract_insert() {
        let ops = extract_table_operations("INSERT INTO users (name) VALUES ('test')").unwrap();
        assert!(ops.write.contains("users"));
        assert!(ops.read.is_empty());
    }

    #[test]
    fn test_categorize_insert_select() {
        let ops = extract_table_operations(
            "INSERT INTO archive SELECT * FROM logs WHERE created_at < '2024-01-01'",
        )
        .unwrap();
        assert!(ops.write.contains("archive"));
        assert!(ops.read.contains("logs"));
    }

    #[test]
    fn test_extract_update() {
        let ops =
            extract_table_operations("UPDATE users SET status = 'active' WHERE id = 1").unwrap();
        assert!(ops.write.contains("users"));
    }

    #[test]
    fn test_extract_delete() {
        let ops = extract_table_operations("DELETE FROM users WHERE id = 1").unwrap();
        assert!(ops.write.contains("users"));
    }

    #[test]
    fn test_extract_cte() {
        let ops = extract_table_operations(
            "WITH active AS (SELECT * FROM users WHERE active = 1) SELECT * FROM active JOIN orders ON active.id = orders.user_id"
        ).unwrap();
        assert!(ops.read.contains("users"));
        assert!(ops.read.contains("orders"));
    }

    #[test]
    fn test_extract_union() {
        let ops =
            extract_table_operations("SELECT id FROM users UNION SELECT id FROM admins").unwrap();
        assert!(ops.read.contains("users"));
        assert!(ops.read.contains("admins"));
    }

    #[test]
    fn test_invalid_sql() {
        let result = extract_table_operations("NOT VALID SQL AT ALL");
        assert!(result.is_err());
    }

    #[test]
    fn test_multiple_statements() {
        let ops =
            extract_table_operations("SELECT * FROM users; INSERT INTO logs (msg) VALUES ('test')")
                .unwrap();
        assert!(ops.read.contains("users"));
        assert!(ops.write.contains("logs"));
    }

    fn sorted(tables: &HashSet<String>) -> Vec<&str> {
        let mut tables: Vec<&str> = tables.iter().map(String::as_str).collect();
        tables.sort_unstable();
        tables
    }

    #[test]
    fn test_write_target_is_not_a_read() {
        for sql in [
            "INSERT INTO logs VALUES (1)",
            "REPLACE INTO logs VALUES (1)",
            "UPDATE logs SET id = 2 WHERE id = 1",
            "DELETE FROM logs WHERE id = 1",
            "CREATE TABLE logs (id INTEGER)",
            "CREATE INDEX by_id ON logs (id)",
            "ALTER TABLE logs ADD COLUMN name TEXT",
            "DROP TABLE logs",
        ] {
            let ops = extract_table_operations(sql).unwrap();
            assert_eq!(sorted(&ops.write), ["logs"], "{sql}");
            assert!(ops.read.is_empty(), "{sql}: {:?}", ops.read);
            assert!(ops.unverifiable.is_none(), "{sql}");
        }
    }

    #[test]
    fn test_write_target_also_read() {
        for sql in [
            "INSERT INTO logs SELECT * FROM logs",
            "UPDATE logs SET id = (SELECT max(id) FROM logs)",
            "INSERT INTO logs VALUES (1) RETURNING id",
            "UPDATE logs SET id = 2 RETURNING id",
            "DELETE FROM logs RETURNING id",
        ] {
            let ops = extract_table_operations(sql).unwrap();
            assert_eq!(sorted(&ops.write), ["logs"], "{sql}");
            assert_eq!(sorted(&ops.read), ["logs"], "{sql}");
        }
    }

    #[test]
    fn test_nested_write_statement() {
        let ops = extract_table_operations("WITH x AS (SELECT 1) DELETE FROM logs").unwrap();
        assert_eq!(sorted(&ops.write), ["logs"]);
    }

    #[test]
    fn test_rename_reads_the_old_name_and_writes_both() {
        let ops = extract_table_operations("ALTER TABLE logs RENAME TO archive").unwrap();
        assert_eq!(sorted(&ops.read), ["logs"]);
        assert_eq!(sorted(&ops.write), ["archive", "logs"]);
    }

    #[test]
    fn test_trigger_includes_its_body() {
        let ops = extract_table_operations(
            "CREATE TRIGGER t AFTER INSERT ON users BEGIN \
             INSERT INTO logs SELECT name FROM accounts; END",
        )
        .unwrap();
        assert_eq!(sorted(&ops.read), ["accounts", "users"]);
        assert_eq!(sorted(&ops.write), ["logs", "users"]);
    }

    #[test]
    fn test_table_names_are_unquoted_and_unqualified() {
        for (sql, expected) in [
            (r#"SELECT * FROM "users""#, "users"),
            ("SELECT * FROM `users`", "users"),
            ("SELECT * FROM [users]", "users"),
            ("SELECT * FROM 'users'", "users"),
            ("SELECT * FROM main.users", "users"),
            (r#"SELECT * FROM "MAIN"."users""#, "users"),
            ("SELECT * FROM other.users", "other.users"),
        ] {
            let ops = extract_table_operations(sql).unwrap();
            assert_eq!(sorted(&ops.read), [expected], "{sql}");
        }
    }

    #[test]
    fn test_unverifiable_statements() {
        for sql in [
            "CREATE VIRTUAL TABLE search USING fts5(body)",
            "DROP TRIGGER t",
        ] {
            let ops = extract_table_operations(sql).unwrap();
            assert!(ops.unverifiable.is_some(), "{sql}");
        }
    }

    #[test]
    fn test_with_names_are_not_tables() {
        for sql in [
            "WITH a AS (SELECT * FROM users) SELECT * FROM a",
            "WITH a AS (SELECT * FROM users) SELECT * FROM A AS b JOIN \"a\" ON 1",
            "WITH a AS (SELECT * FROM users), b AS (SELECT * FROM a) SELECT * FROM b",
            "WITH b AS (SELECT * FROM a), a AS (SELECT * FROM users) SELECT * FROM b",
            "WITH RECURSIVE a(n) AS (SELECT id FROM users UNION SELECT n + 1 FROM a) SELECT * FROM a",
            "WITH a AS (SELECT * FROM users) SELECT 1 ORDER BY (SELECT id FROM a)",
            "WITH a AS (SELECT 1) SELECT * FROM (SELECT * FROM users WHERE id IN (SELECT * FROM a))",
        ] {
            let ops = extract_table_operations(sql).unwrap();
            assert_eq!(sorted(&ops.read), ["users"], "{sql}");
        }
    }

    #[test]
    fn test_with_names_do_not_hide_tables() {
        for sql in [
            // Outside the query that the clause belongs to
            "SELECT (WITH users AS (SELECT 1) SELECT 1), name FROM users",
            "SELECT * FROM users WHERE id IN (WITH users AS (SELECT 1) SELECT * FROM users)",
            "SELECT * FROM (WITH users AS (SELECT 1) SELECT * FROM users) JOIN users",
            // A name with a schema is always a table
            "WITH users AS (SELECT 1) SELECT * FROM main.users",
            // RETURNING reads the target
            "WITH users AS (SELECT 1) DELETE FROM users RETURNING *",
        ] {
            let ops = extract_table_operations(sql).unwrap();
            assert_eq!(sorted(&ops.read), ["users"], "{sql}");
        }
    }

    #[test]
    fn test_with_names_do_not_hide_write_targets() {
        let ops = extract_table_operations("WITH users AS (SELECT 1) DELETE FROM users").unwrap();
        assert_eq!(sorted(&ops.write), ["users"]);
    }

    #[test]
    fn test_parser_panic_is_an_error() {
        for sql in ["SELECT a MATCH", "SELECT a REGEXP )"] {
            assert!(extract_table_operations(sql).is_err(), "{sql}");
        }
    }
}
