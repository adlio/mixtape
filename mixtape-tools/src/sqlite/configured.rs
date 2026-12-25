//! Configured tool wrappers with permission support
//!
//! This module provides wrapper tools that enforce database path and table
//! permission restrictions configured at tool creation time.

use crate::prelude::*;
use crate::sqlite::config::{SqliteConfig, TablePermissionMode};
use crate::sqlite::error::SqliteToolError;
use crate::sqlite::pragma::Pragma;
use crate::sqlite::query::{
    BulkInsertInput, BulkInsertTool, ReadQueryInput, ReadQueryTool, SchemaQueryInput,
    SchemaQueryTool, WriteQueryInput, WriteQueryTool,
};
use crate::sqlite::sql_parser::extract_table_operations;
use std::sync::Arc;

/// Whether this is a table of SQLite's own that describes other tables, or holds
/// samples of their data
fn is_internal_table(table: &str) -> bool {
    let name = table
        .rsplit('.')
        .next()
        .unwrap_or(table)
        .to_ascii_lowercase();
    name.starts_with("sqlite_") || name.starts_with("pragma_") || name == "dbstat"
}

/// Whether this is one of the names of SQLite's own schema table
fn is_schema_table(table: &str) -> bool {
    let name = table.rsplit('.').next().unwrap_or(table);
    [
        "sqlite_master",
        "sqlite_schema",
        "sqlite_temp_master",
        "sqlite_temp_schema",
    ]
    .iter()
    .any(|schema_table| name.eq_ignore_ascii_case(schema_table))
}

fn check_read(config: &SqliteConfig, table: &str) -> Result<(), SqliteToolError> {
    let hides_tables = matches!(
        config.table_permissions.read,
        TablePermissionMode::DenyList(_)
    );
    if !config.can_read(table) || (hides_tables && is_internal_table(table)) {
        return Err(SqliteToolError::PermissionDenied {
            operation: "read".to_string(),
            table: table.to_string(),
        });
    }
    Ok(())
}

fn check_pragma(config: &SqliteConfig, pragma: &Pragma) -> Result<(), SqliteToolError> {
    if matches!(config.table_permissions.read, TablePermissionMode::AllowAll)
        || pragma.reads_setting()
    {
        return Ok(());
    }
    match pragma.table() {
        Some(table) => check_read(config, &table),
        None => Err(SqliteToolError::InvalidQuery(
            "This pragma is not allowed when read permissions are configured, because it can report on any table".to_string(),
        )),
    }
}

/// Validate query permissions against the configuration
fn validate_query(config: &SqliteConfig, sql: &str) -> Result<(), SqliteToolError> {
    // Whether the pragma changes anything is up to the read tool, which is the
    // only one that runs pragmas
    if let Some(pragma) = Pragma::parse(sql) {
        return check_pragma(config, &pragma);
    }

    let ops =
        extract_table_operations(sql).map_err(|e| SqliteToolError::InvalidQuery(e.to_string()))?;

    if config.table_permissions.is_restricted() {
        if let Some(statement) = ops.unverifiable {
            return Err(SqliteToolError::InvalidQuery(format!(
                "{statement} is not allowed when table permissions are configured, because the tables it uses can't be checked"
            )));
        }
        // With `PRAGMA writable_schema`, writing to the schema table can point
        // a permitted table name at another table's data
        if let Some(table) = ops.write.iter().find(|table| is_schema_table(table)) {
            return Err(SqliteToolError::PermissionDenied {
                operation: "write".to_string(),
                table: table.clone(),
            });
        }
    }

    // Check read permissions
    for table in &ops.read {
        check_read(config, table)?;
    }

    // Check write permissions
    for table in &ops.write {
        if !config.can_write(table) {
            return Err(SqliteToolError::PermissionDenied {
                operation: "write".to_string(),
                table: table.clone(),
            });
        }
    }

    Ok(())
}

/// A ReadQueryTool with permission configuration
pub struct ConfiguredReadQueryTool {
    config: Arc<SqliteConfig>,
    inner: ReadQueryTool,
}

impl ConfiguredReadQueryTool {
    /// Create a new configured read query tool
    pub fn new(config: SqliteConfig) -> Self {
        Self {
            config: Arc::new(config),
            inner: ReadQueryTool,
        }
    }

    /// Create with a shared config (useful when multiple tools share permissions)
    pub fn with_shared_config(config: Arc<SqliteConfig>) -> Self {
        Self {
            config,
            inner: ReadQueryTool,
        }
    }
}

impl Tool for ConfiguredReadQueryTool {
    type Input = ReadQueryInput;

    fn name(&self) -> &str {
        self.inner.name()
    }

    fn description(&self) -> &str {
        self.inner.description()
    }

    async fn execute(&self, mut input: Self::Input) -> Result<ToolResult, ToolError> {
        input.db_path = self.config.effective_db_path(input.db_path);
        validate_query(&self.config, &input.query)?;
        self.inner.execute(input).await
    }
}

/// A WriteQueryTool with permission configuration
pub struct ConfiguredWriteQueryTool {
    config: Arc<SqliteConfig>,
    inner: WriteQueryTool,
}

impl ConfiguredWriteQueryTool {
    /// Create a new configured write query tool
    pub fn new(config: SqliteConfig) -> Self {
        Self {
            config: Arc::new(config),
            inner: WriteQueryTool,
        }
    }

    /// Create with a shared config
    pub fn with_shared_config(config: Arc<SqliteConfig>) -> Self {
        Self {
            config,
            inner: WriteQueryTool,
        }
    }
}

impl Tool for ConfiguredWriteQueryTool {
    type Input = WriteQueryInput;

    fn name(&self) -> &str {
        self.inner.name()
    }

    fn description(&self) -> &str {
        self.inner.description()
    }

    async fn execute(&self, mut input: Self::Input) -> Result<ToolResult, ToolError> {
        input.db_path = self.config.effective_db_path(input.db_path);
        validate_query(&self.config, &input.query)?;
        self.inner.execute(input).await
    }
}

/// A SchemaQueryTool with permission configuration
pub struct ConfiguredSchemaQueryTool {
    config: Arc<SqliteConfig>,
    inner: SchemaQueryTool,
}

impl ConfiguredSchemaQueryTool {
    /// Create a new configured schema query tool
    pub fn new(config: SqliteConfig) -> Self {
        Self {
            config: Arc::new(config),
            inner: SchemaQueryTool,
        }
    }

    /// Create with a shared config
    pub fn with_shared_config(config: Arc<SqliteConfig>) -> Self {
        Self {
            config,
            inner: SchemaQueryTool,
        }
    }
}

impl Tool for ConfiguredSchemaQueryTool {
    type Input = SchemaQueryInput;

    fn name(&self) -> &str {
        self.inner.name()
    }

    fn description(&self) -> &str {
        self.inner.description()
    }

    async fn execute(&self, mut input: Self::Input) -> Result<ToolResult, ToolError> {
        input.db_path = self.config.effective_db_path(input.db_path);
        validate_query(&self.config, &input.query)?;
        self.inner.execute(input).await
    }
}

/// A BulkInsertTool with permission configuration
pub struct ConfiguredBulkInsertTool {
    config: Arc<SqliteConfig>,
    inner: BulkInsertTool,
}

impl ConfiguredBulkInsertTool {
    /// Create a new configured bulk insert tool
    pub fn new(config: SqliteConfig) -> Self {
        Self {
            config: Arc::new(config),
            inner: BulkInsertTool,
        }
    }

    /// Create with a shared config
    pub fn with_shared_config(config: Arc<SqliteConfig>) -> Self {
        Self {
            config,
            inner: BulkInsertTool,
        }
    }
}

impl Tool for ConfiguredBulkInsertTool {
    type Input = BulkInsertInput;

    fn name(&self) -> &str {
        self.inner.name()
    }

    fn description(&self) -> &str {
        self.inner.description()
    }

    async fn execute(&self, mut input: Self::Input) -> Result<ToolResult, ToolError> {
        input.db_path = self.config.effective_db_path(input.db_path);
        if !self.config.can_write(&input.table) {
            return Err(SqliteToolError::PermissionDenied {
                operation: "write".to_string(),
                table: input.table.clone(),
            }
            .into());
        }
        self.inner.execute(input).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sqlite::test_utils::TestDatabase;

    #[tokio::test]
    async fn test_configured_read_tool_allows_permitted_table() {
        let db = TestDatabase::with_schema(
            "CREATE TABLE users (id INTEGER, name TEXT);
             INSERT INTO users VALUES (1, 'Alice');",
        )
        .await;

        let config = SqliteConfig::builder()
            .db_path(db.key())
            .allow_read(["users"])
            .build()
            .unwrap();

        let tool = ConfiguredReadQueryTool::new(config);
        let result = tool
            .execute(ReadQueryInput::new("SELECT * FROM users"))
            .await;

        assert!(result.is_ok());
    }

    #[tokio::test]
    async fn test_configured_read_tool_denies_unpermitted_table() {
        let db = TestDatabase::with_schema(
            "CREATE TABLE secrets (id INTEGER, data TEXT);
             INSERT INTO secrets VALUES (1, 'secret data');",
        )
        .await;

        let config = SqliteConfig::builder()
            .db_path(db.key())
            .allow_read(["users"]) // secrets not in allow list
            .build()
            .unwrap();

        let tool = ConfiguredReadQueryTool::new(config);
        let result = tool
            .execute(ReadQueryInput::new("SELECT * FROM secrets"))
            .await;

        assert!(result.is_err());
        let err_msg = result.unwrap_err().to_string();
        assert!(err_msg.contains("Permission denied"));
        assert!(err_msg.contains("secrets"));
    }

    #[tokio::test]
    async fn test_configured_write_tool_allows_permitted_table() {
        let db = TestDatabase::with_schema("CREATE TABLE orders (id INTEGER, amount REAL);").await;

        let config = SqliteConfig::builder()
            .db_path(db.key())
            .allow_write(["orders"])
            .build()
            .unwrap();

        let tool = ConfiguredWriteQueryTool::new(config);
        let result = tool
            .execute(WriteQueryInput {
                query: "INSERT INTO orders VALUES (1, 99.99)".to_string(),
                params: vec![],
                db_path: None,
            })
            .await;

        assert!(result.is_ok());
    }

    #[tokio::test]
    async fn test_configured_write_tool_denies_unpermitted_table() {
        let db = TestDatabase::with_schema("CREATE TABLE audit_log (id INTEGER, msg TEXT);").await;

        let config = SqliteConfig::builder()
            .db_path(db.key())
            .deny_write(["audit_log"])
            .build()
            .unwrap();

        let tool = ConfiguredWriteQueryTool::new(config);
        let result = tool
            .execute(WriteQueryInput {
                query: "INSERT INTO audit_log VALUES (1, 'hacked')".to_string(),
                params: vec![],
                db_path: None,
            })
            .await;

        assert!(result.is_err());
        let err_msg = result.unwrap_err().to_string();
        assert!(err_msg.contains("Permission denied"));
        assert!(err_msg.contains("audit_log"));
    }

    #[tokio::test]
    async fn test_configured_tool_uses_configured_db_path() {
        let db = TestDatabase::with_schema("CREATE TABLE test (id INTEGER);").await;

        let config = SqliteConfig::builder().db_path(db.key()).build().unwrap();

        let tool = ConfiguredReadQueryTool::new(config);

        // Input provides a different path, but configured path should be used
        let result = tool
            .execute(ReadQueryInput::new("SELECT * FROM test").db_path("/nonexistent/path.db"))
            .await;

        // Should succeed because it uses the configured path, not the input path
        assert!(result.is_ok());
    }

    #[tokio::test]
    async fn test_configured_bulk_insert_checks_permissions() {
        let db = TestDatabase::with_schema("CREATE TABLE users (id INTEGER, name TEXT);").await;

        let config = SqliteConfig::builder()
            .db_path(db.key())
            .deny_write(["users"])
            .build()
            .unwrap();

        let tool = ConfiguredBulkInsertTool::new(config);
        let mut record = serde_json::Map::new();
        record.insert("id".to_string(), serde_json::json!(1));
        record.insert("name".to_string(), serde_json::json!("Alice"));

        let result = tool
            .execute(BulkInsertInput {
                table: "users".to_string(),
                data: vec![record],
                batch_size: 1000,
                db_path: None,
            })
            .await;

        assert!(result.is_err());
        let err_msg = result.unwrap_err().to_string();
        assert!(err_msg.contains("Permission denied"));
    }

    #[tokio::test]
    async fn test_read_only_config_blocks_all_writes() {
        let db = TestDatabase::with_schema("CREATE TABLE data (id INTEGER);").await;

        let config = SqliteConfig::builder()
            .db_path(db.key())
            .read_only()
            .build()
            .unwrap();

        let tool = ConfiguredWriteQueryTool::new(config);
        let result = tool
            .execute(WriteQueryInput {
                query: "INSERT INTO data VALUES (1)".to_string(),
                params: vec![],
                db_path: None,
            })
            .await;

        assert!(result.is_err());
    }

    #[tokio::test]
    async fn test_shared_config_between_tools() {
        let db = TestDatabase::with_schema(
            "CREATE TABLE users (id INTEGER, name TEXT);
             CREATE TABLE orders (id INTEGER, user_id INTEGER);",
        )
        .await;

        let config = Arc::new(
            SqliteConfig::builder()
                .db_path(db.key())
                .allow_read(["users", "orders"])
                .allow_write(["orders"])
                .build()
                .unwrap(),
        );

        let read_tool = ConfiguredReadQueryTool::with_shared_config(config.clone());
        let write_tool = ConfiguredWriteQueryTool::with_shared_config(config.clone());

        // Read from users should work
        assert!(read_tool
            .execute(ReadQueryInput::new("SELECT * FROM users"))
            .await
            .is_ok());

        // Write to users should fail
        assert!(write_tool
            .execute(WriteQueryInput {
                query: "INSERT INTO users VALUES (1, 'test')".to_string(),
                params: vec![],
                db_path: None,
            })
            .await
            .is_err());

        // Write to orders should work
        assert!(write_tool
            .execute(WriteQueryInput {
                query: "INSERT INTO orders VALUES (1, 1)".to_string(),
                params: vec![],
                db_path: None,
            })
            .await
            .is_ok());
    }

    const RESTRICTED_SCHEMA: &str = "
        CREATE TABLE allowed (id INTEGER PRIMARY KEY, name TEXT);
        INSERT INTO allowed VALUES (1, 'Alice');
        CREATE TABLE restricted (id INTEGER, secret TEXT);
        INSERT INTO restricted VALUES (1, 'hunter2');";

    /// Configurations that each keep `restricted` from being read
    fn configs_hiding_restricted(db: &TestDatabase) -> [SqliteConfig; 2] {
        let builder = || SqliteConfig::builder().db_path(db.key());
        [
            builder().allow_read(["allowed"]).build().unwrap(),
            builder().deny_read(["restricted"]).build().unwrap(),
        ]
    }

    fn write_input(query: &str) -> WriteQueryInput {
        WriteQueryInput {
            query: query.to_string(),
            params: vec![],
            db_path: None,
        }
    }

    fn schema_input(query: &str) -> SchemaQueryInput {
        SchemaQueryInput {
            query: query.to_string(),
            params: vec![],
            db_path: None,
        }
    }

    fn assert_denied(result: Result<ToolResult, ToolError>, query: &str) {
        let message = match result {
            Ok(_) => panic!("not denied: {query}"),
            Err(error) => error.to_string(),
        };
        assert!(
            message.contains("Permission denied") && message.contains("restricted"),
            "{query}: {message}"
        );
    }

    #[tokio::test]
    async fn test_restricted_table_cannot_be_read_from_any_clause() {
        const SUBQUERY: &str = "(SELECT secret FROM restricted)";
        let queries = [
            "SELECT {} FROM allowed",
            "SELECT name AS n, {} AS s FROM allowed",
            "SELECT upper({}) FROM allowed",
            "SELECT CAST({} AS TEXT) FROM allowed",
            "SELECT {} || '' COLLATE NOCASE FROM allowed",
            "SELECT CASE WHEN 1 THEN {} END FROM allowed",
            "SELECT group_concat({}) FROM allowed",
            "SELECT count(*) FILTER (WHERE {} IS NOT NULL) FROM allowed",
            "SELECT row_number() OVER (ORDER BY {}) FROM allowed",
            "SELECT row_number() OVER w FROM allowed WINDOW w AS (PARTITION BY {})",
            "SELECT (SELECT {}) FROM allowed",
            "SELECT DISTINCT {} FROM allowed",
            "SELECT * FROM {}",
            "SELECT * FROM allowed JOIN allowed AS b ON {} IS NOT NULL",
            "SELECT * FROM allowed WHERE name < {}",
            "SELECT * FROM allowed WHERE {} IS NOT NULL",
            "SELECT * FROM allowed WHERE name LIKE {}",
            "SELECT * FROM allowed WHERE name IN {}",
            "SELECT * FROM allowed WHERE (id, name) = (1, {})",
            "SELECT * FROM allowed WHERE EXISTS {}",
            "SELECT count(*) FROM allowed GROUP BY {}",
            "SELECT count(*) FROM allowed GROUP BY id HAVING {} IS NOT NULL",
            "SELECT * FROM allowed ORDER BY {}",
            "SELECT * FROM allowed LIMIT length({})",
            "SELECT * FROM allowed LIMIT 1 OFFSET length({})",
            "SELECT name FROM allowed UNION SELECT {}",
            "WITH allowed AS (VALUES ({})) SELECT * FROM allowed",
            "WITH allowed AS (SELECT {} AS s) SELECT s FROM allowed",
            "EXPLAIN SELECT {} FROM allowed",
        ];

        let db = TestDatabase::with_schema(RESTRICTED_SCHEMA).await;
        for query in queries {
            let query = query.replace("{}", SUBQUERY);
            // Make sure that SQLite accepts it, so it's the permissions that stop it
            db.query(&query);
            for config in configs_hiding_restricted(&db) {
                let tool = ConfiguredReadQueryTool::new(config);
                assert_denied(tool.execute(ReadQueryInput::new(&query)).await, &query);
            }
        }
    }

    #[tokio::test]
    async fn test_restricted_table_is_recognized_however_it_is_written() {
        let db = TestDatabase::with_schema(RESTRICTED_SCHEMA).await;
        for name in [
            "RESTRICTED",
            "\"restricted\"",
            "`restricted`",
            "[restricted]",
            "'restricted'",
            "main.restricted",
            "\"main\".\"Restricted\"",
        ] {
            let query = format!("SELECT * FROM {name}");
            db.query(&query);
            for config in configs_hiding_restricted(&db) {
                let tool = ConfiguredReadQueryTool::new(config);
                let error = tool
                    .execute(ReadQueryInput::new(&query))
                    .await
                    .unwrap_err()
                    .to_string();
                assert!(error.contains("Permission denied"), "{query}: {error}");
            }
        }
    }

    #[tokio::test]
    async fn test_allowed_table_is_recognized_however_it_is_written() {
        let db = TestDatabase::with_schema(RESTRICTED_SCHEMA).await;
        for config in configs_hiding_restricted(&db) {
            let tool = ConfiguredReadQueryTool::new(config);
            for query in [
                "SELECT * FROM ALLOWED",
                "SELECT * FROM \"main\".\"allowed\"",
                "SELECT (SELECT max(id) FROM allowed) FROM allowed ORDER BY (SELECT 1)",
            ] {
                tool.execute(ReadQueryInput::new(query)).await.unwrap();
            }
        }
    }

    #[tokio::test]
    async fn test_restricted_table_cannot_be_copied_by_a_write() {
        let db = TestDatabase::with_schema(RESTRICTED_SCHEMA).await;
        for query in [
            "INSERT INTO allowed (name) SELECT secret FROM restricted",
            "INSERT INTO allowed (name) VALUES ((SELECT secret FROM restricted))",
            "INSERT INTO allowed VALUES (1, 'x') ON CONFLICT (id) DO UPDATE SET name = (SELECT secret FROM restricted)",
            "UPDATE allowed SET name = (SELECT secret FROM restricted)",
            "UPDATE allowed SET name = r.secret FROM restricted AS r",
            "UPDATE allowed SET id = 1 WHERE EXISTS (SELECT 1 FROM restricted)",
            "DELETE FROM allowed WHERE name = (SELECT secret FROM restricted)",
            "DELETE FROM allowed RETURNING (SELECT secret FROM restricted)",
        ] {
            for config in configs_hiding_restricted(&db) {
                let tool = ConfiguredWriteQueryTool::new(config);
                assert_denied(tool.execute(write_input(query)).await, query);
            }
        }
        assert_eq!(db.query("SELECT name FROM allowed"), [["Alice"]]);
    }

    #[tokio::test]
    async fn test_restricted_table_cannot_be_exposed_by_a_schema_change() {
        let db = TestDatabase::with_schema(RESTRICTED_SCHEMA).await;
        for query in [
            "CREATE TABLE copy AS SELECT * FROM restricted",
            "CREATE VIEW copy AS SELECT * FROM restricted",
            "ALTER TABLE restricted RENAME TO copy",
            "CREATE TRIGGER t AFTER INSERT ON allowed BEGIN UPDATE allowed SET name = (SELECT secret FROM restricted); END",
            "CREATE TRIGGER t AFTER UPDATE ON restricted BEGIN INSERT INTO allowed (name) VALUES (NEW.secret); END",
        ] {
            for config in configs_hiding_restricted(&db) {
                let tool = ConfiguredSchemaQueryTool::new(config);
                assert_denied(tool.execute(schema_input(query)).await, query);
            }
        }
    }

    #[tokio::test]
    async fn test_schema_changes_need_write_permission() {
        let db = TestDatabase::with_schema(RESTRICTED_SCHEMA).await;
        let config = SqliteConfig::builder()
            .db_path(db.key())
            .deny_write(["restricted"])
            .build()
            .unwrap();
        let tool = ConfiguredSchemaQueryTool::new(config);

        for query in [
            "DROP TABLE restricted",
            "ALTER TABLE restricted ADD COLUMN extra TEXT",
            "CREATE INDEX i ON restricted (id)",
        ] {
            assert_denied(tool.execute(schema_input(query)).await, query);
        }

        tool.execute(schema_input("CREATE TABLE notes (id INTEGER)"))
            .await
            .unwrap();
        tool.execute(schema_input("DROP TABLE notes"))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn test_read_tool_checks_writes_after_a_with_clause() {
        let db = TestDatabase::with_schema(RESTRICTED_SCHEMA).await;
        let config = SqliteConfig::builder()
            .db_path(db.key())
            .read_only()
            .build()
            .unwrap();

        let query = "WITH x AS (SELECT 1) DELETE FROM restricted";
        let result = ConfiguredReadQueryTool::new(config)
            .execute(ReadQueryInput::new(query))
            .await;

        assert_denied(result, query);
        assert_eq!(db.query("SELECT count(*) FROM restricted"), [[1]]);
    }

    #[tokio::test]
    async fn test_uncheckable_statements_need_unrestricted_tables() {
        let query = "CREATE VIRTUAL TABLE search USING fts5(name)";
        let db = TestDatabase::with_schema(RESTRICTED_SCHEMA).await;

        for config in configs_hiding_restricted(&db) {
            let error = ConfiguredSchemaQueryTool::new(config)
                .execute(schema_input(query))
                .await
                .unwrap_err()
                .to_string();
            assert!(error.contains("can't be checked"), "{error}");
        }

        let unrestricted = SqliteConfig::builder().db_path(db.key()).build().unwrap();
        ConfiguredSchemaQueryTool::new(unrestricted)
            .execute(schema_input(query))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn test_schema_table_cannot_be_rewritten() {
        let db = TestDatabase::with_schema(RESTRICTED_SCHEMA).await;
        db.execute("PRAGMA writable_schema = ON");
        for config in configs_hiding_restricted(&db) {
            let error = ConfiguredWriteQueryTool::new(config)
                .execute(write_input(
                    "UPDATE sqlite_schema SET rootpage = 3 WHERE name = 'allowed'",
                ))
                .await
                .unwrap_err()
                .to_string();
            assert!(error.contains("Permission denied"), "{error}");
        }
    }

    #[tokio::test]
    async fn test_bulk_insert_names_cannot_contain_sql() {
        for (table, column) in [
            (
                "allowed",
                "name\") SELECT secret FROM restricted WHERE ?1 IS NOT NULL --",
            ),
            (
                "allowed\" (name) SELECT secret FROM restricted WHERE ?1 IS NOT NULL --",
                "name",
            ),
        ] {
            let db = TestDatabase::with_schema(RESTRICTED_SCHEMA).await;
            let config = SqliteConfig::builder()
                .db_path(db.key())
                .deny_read(["restricted"])
                .build()
                .unwrap();
            let mut record = serde_json::Map::new();
            record.insert(column.to_string(), serde_json::json!("x"));

            let result = ConfiguredBulkInsertTool::new(config)
                .execute(BulkInsertInput {
                    table: table.to_string(),
                    data: vec![record],
                    batch_size: 1000,
                    db_path: None,
                })
                .await;

            assert!(result.is_err(), "{table}: {column}");
            assert_eq!(db.query("SELECT name FROM allowed"), [["Alice"]]);
        }
    }

    #[tokio::test]
    async fn test_with_queries_on_allowed_tables() {
        let db = TestDatabase::with_schema(RESTRICTED_SCHEMA).await;
        for config in configs_hiding_restricted(&db) {
            let tool = ConfiguredReadQueryTool::new(config);
            let query = "WITH a AS (SELECT name FROM allowed) SELECT * FROM a";
            tool.execute(ReadQueryInput::new(query)).await.unwrap();

            let query = "WITH a AS (SELECT secret FROM restricted) SELECT * FROM a";
            assert_denied(tool.execute(ReadQueryInput::new(query)).await, query);
        }
    }

    #[tokio::test]
    async fn test_schema_of_restricted_table_is_hidden() {
        let db = TestDatabase::with_schema(RESTRICTED_SCHEMA).await;
        for config in configs_hiding_restricted(&db) {
            let tool = ConfiguredReadQueryTool::new(config);
            for query in [
                "SELECT sql FROM sqlite_master",
                "SELECT sql FROM main.SQLITE_SCHEMA",
                "SELECT * FROM pragma_table_info('restricted')",
                "SELECT * FROM dbstat",
                "PRAGMA table_info(restricted)",
                "PRAGMA main.table_xinfo('Restricted')",
                "PRAGMA table_info(/**/restricted)",
                "PRAGMA table_list",
                "PRAGMA integrity_check",
            ] {
                assert!(
                    tool.execute(ReadQueryInput::new(query)).await.is_err(),
                    "{query}"
                );
            }
            for query in [
                "PRAGMA table_info(allowed)",
                "PRAGMA index_list('allowed')",
                "PRAGMA user_version",
            ] {
                tool.execute(ReadQueryInput::new(query)).await.unwrap();
            }
        }
    }

    #[tokio::test]
    async fn test_allow_list_can_name_an_internal_table() {
        let db = TestDatabase::with_schema(RESTRICTED_SCHEMA).await;
        let config = SqliteConfig::builder()
            .db_path(db.key())
            .allow_read(["sqlite_schema"])
            .build()
            .unwrap();
        ConfiguredReadQueryTool::new(config)
            .execute(ReadQueryInput::new("SELECT name FROM sqlite_schema"))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn test_locked_database_is_not_matched_by_file_name() {
        // Another database with the same file name is open
        let db = TestDatabase::with_name("locked_by_name.db").await;
        db.execute("CREATE TABLE t (id INTEGER)");
        let config = SqliteConfig::builder()
            .db_path("locked_by_name.db")
            .build()
            .unwrap();

        let error = ConfiguredReadQueryTool::new(config)
            .execute(ReadQueryInput::new("SELECT * FROM t"))
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("Database not found"), "{error}");
    }
}
