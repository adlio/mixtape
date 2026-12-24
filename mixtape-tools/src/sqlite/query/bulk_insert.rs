//! Bulk insert tool

use crate::prelude::*;
use crate::sqlite::error::SqliteToolError;
use crate::sqlite::manager::with_connection;
use crate::sqlite::types::{json_to_sql, quote_identifier};

/// Input for bulk insert operation
#[derive(Debug, Deserialize, JsonSchema)]
pub struct BulkInsertInput {
    /// Table name to insert into
    pub table: String,

    /// Array of records to insert. Each record is an object with column names as keys.
    pub data: Vec<serde_json::Map<String, serde_json::Value>>,

    /// Number of records to insert per batch (default: 1000)
    #[serde(default = "default_batch_size")]
    pub batch_size: usize,

    /// Database file path. If not specified, uses the default database.
    #[serde(default)]
    pub db_path: Option<String>,
}

fn default_batch_size() -> usize {
    1000
}

/// Bulk insert result
#[derive(Debug, Serialize, JsonSchema)]
struct BulkInsertResult {
    status: String,
    total_inserted: usize,
    batches: usize,
}

/// Run `f` so that its changes are undone if it fails. Unlike a transaction, this
/// also works while the caller has a transaction open.
fn in_savepoint(
    conn: &rusqlite::Connection,
    f: impl FnOnce() -> rusqlite::Result<()>,
) -> rusqlite::Result<()> {
    conn.execute_batch("SAVEPOINT bulk_insert")?;
    let result = f().and_then(|()| conn.execute_batch("RELEASE bulk_insert"));
    if result.is_err() {
        // This fails only if the error already ended the transaction
        let _ = conn.execute_batch("ROLLBACK TO bulk_insert; RELEASE bulk_insert");
    }
    result
}

/// Tool for efficiently inserting multiple records (DESTRUCTIVE)
///
/// Inserts records in batches using transactions for efficiency. If a
/// record can't be inserted, its batch is undone and earlier batches are kept.
/// Each record is an object with column names as keys.
pub struct BulkInsertTool;

impl Tool for BulkInsertTool {
    type Input = BulkInsertInput;

    fn name(&self) -> &str {
        "sqlite_bulk_insert"
    }

    fn description(&self) -> &str {
        "Efficiently insert multiple records into a table using batched transactions. Each record is an object with column names as keys."
    }

    async fn execute(&self, input: Self::Input) -> Result<ToolResult, ToolError> {
        if input.data.is_empty() {
            return Ok(ToolResult::Json(serde_json::json!({
                "status": "success",
                "total_inserted": 0,
                "batches": 0,
                "message": "No data to insert"
            })));
        }

        let table = input.table;
        let data = input.data;
        let batch_size = input.batch_size.max(1);

        let result = with_connection(input.db_path, move |conn| {
            // Get column names from first record
            let columns: Vec<&String> = data[0].keys().collect();
            if columns.is_empty() {
                return Err(SqliteToolError::InvalidQuery(
                    "Records must have at least one column".to_string(),
                ));
            }

            // Build INSERT statement
            let column_names = columns
                .iter()
                .map(|c| quote_identifier(c))
                .collect::<Vec<_>>()
                .join(", ");
            let placeholders = columns.iter().map(|_| "?").collect::<Vec<_>>().join(", ");

            let sql = format!(
                "INSERT INTO {} ({}) VALUES ({})",
                quote_identifier(&table),
                column_names,
                placeholders
            );

            let mut total_inserted = 0;
            let mut batches = 0;

            // Process in batches
            for chunk in data.chunks(batch_size) {
                in_savepoint(conn, || {
                    let mut stmt = conn.prepare(&sql)?;
                    for record in chunk {
                        // Collect values in column order
                        let values = columns.iter().map(|col| {
                            json_to_sql(record.get(*col).unwrap_or(&serde_json::Value::Null))
                        });
                        stmt.execute(rusqlite::params_from_iter(values))?;
                    }
                    Ok(())
                })
                .map_err(|e| {
                    SqliteToolError::QueryError(format!(
                        "{e}. The batch that failed was undone; {total_inserted} records from earlier batches were inserted."
                    ))
                })?;

                total_inserted += chunk.len();
                batches += 1;
            }

            Ok(BulkInsertResult {
                status: "success".to_string(),
                total_inserted,
                batches,
            })
        })
        .await?;

        Ok(ToolResult::Json(serde_json::to_value(result)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sqlite::test_utils::{unwrap_json, TestDatabase};

    #[tokio::test]
    async fn test_bulk_insert() {
        let db =
            TestDatabase::with_schema("CREATE TABLE users (id INTEGER, name TEXT, age INTEGER);")
                .await;

        // Bulk insert
        let tool = BulkInsertTool;
        let mut data = Vec::new();
        for i in 0..100 {
            let mut record = serde_json::Map::new();
            record.insert("id".to_string(), serde_json::json!(i));
            record.insert("name".to_string(), serde_json::json!(format!("User {}", i)));
            record.insert("age".to_string(), serde_json::json!(20 + (i % 50)));
            data.push(record);
        }

        let input = BulkInsertInput {
            table: "users".to_string(),
            data,
            batch_size: 25,
            db_path: Some(db.key()),
        };

        let result = tool.execute(input).await.unwrap();
        let json = unwrap_json(result);

        assert_eq!(json["total_inserted"].as_i64().unwrap(), 100);
        assert_eq!(json["batches"].as_i64().unwrap(), 4);

        // Verify data
        assert_eq!(db.count("users"), 100);
    }

    #[tokio::test]
    async fn test_bulk_insert_empty() {
        let db = TestDatabase::new().await;

        let tool = BulkInsertTool;
        let input = BulkInsertInput {
            table: "users".to_string(),
            data: vec![],
            batch_size: 1000,
            db_path: Some(db.key()),
        };

        let result = tool.execute(input).await.unwrap();
        let json = unwrap_json(result);

        assert_eq!(json["total_inserted"].as_i64().unwrap(), 0);
    }

    #[test]
    fn test_tool_metadata() {
        let tool = BulkInsertTool;
        assert_eq!(tool.name(), "sqlite_bulk_insert");
        assert!(!tool.description().is_empty());
    }

    fn records(ids: &[i64]) -> Vec<serde_json::Map<String, serde_json::Value>> {
        ids.iter()
            .map(|id| serde_json::Map::from_iter([("id".to_string(), serde_json::json!(id))]))
            .collect()
    }

    #[tokio::test]
    async fn test_failed_batch_is_undone() {
        let db = TestDatabase::with_schema("CREATE TABLE t (id INTEGER PRIMARY KEY)").await;
        let insert = |ids: &[i64]| {
            BulkInsertTool.execute(BulkInsertInput {
                table: "t".to_string(),
                data: records(ids),
                batch_size: 2,
                db_path: Some(db.key()),
            })
        };

        // The second batch fails on its second record
        let error = insert(&[1, 2, 3, 1]).await.unwrap_err().to_string();
        assert!(error.contains("2 records from earlier batches"), "{error}");
        assert_eq!(db.query("SELECT id FROM t"), [[1], [2]]);

        // No transaction is left open, so the next call works
        insert(&[3, 4]).await.unwrap();
        db.execute("BEGIN; COMMIT");
        assert_eq!(db.query("SELECT count(*) FROM t"), [[4]]);
    }

    #[tokio::test]
    async fn test_bulk_insert_inside_a_transaction() {
        let db = TestDatabase::with_schema("CREATE TABLE t (id INTEGER PRIMARY KEY)").await;
        let insert = |ids: &[i64]| {
            BulkInsertTool.execute(BulkInsertInput {
                table: "t".to_string(),
                data: records(ids),
                batch_size: 1000,
                db_path: Some(db.key()),
            })
        };

        db.execute("BEGIN");
        insert(&[1]).await.unwrap();
        insert(&[2, 1]).await.unwrap_err();
        // The failure undoes only its own batch
        assert_eq!(db.query("SELECT id FROM t"), [[1]]);
        db.execute("ROLLBACK");
        assert_eq!(db.query("SELECT count(*) FROM t"), [[0]]);
    }

    #[tokio::test]
    async fn test_failure_that_ends_the_transaction() {
        let db = TestDatabase::with_schema(
            "CREATE TABLE t (id INTEGER PRIMARY KEY ON CONFLICT ROLLBACK); INSERT INTO t VALUES (1)",
        )
        .await;
        BulkInsertTool
            .execute(BulkInsertInput {
                table: "t".to_string(),
                data: records(&[2, 1]),
                batch_size: 1000,
                db_path: Some(db.key()),
            })
            .await
            .unwrap_err();
        assert_eq!(db.query("SELECT id FROM t"), [[1]]);
        db.execute("BEGIN; COMMIT");
    }
}
