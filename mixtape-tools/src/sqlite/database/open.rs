//! Open database tool

use crate::prelude::*;
use crate::sqlite::manager::DATABASE_MANAGER;
use std::path::PathBuf;

/// Input for opening a database
#[derive(Debug, Deserialize, JsonSchema)]
pub struct OpenDatabaseInput {
    /// Database file path
    pub db_path: PathBuf,

    /// Whether to create the database if it doesn't exist (default: true)
    #[serde(default = "default_create")]
    pub create: bool,
}

fn default_create() -> bool {
    true
}

/// Tool for opening or creating a SQLite database connection
///
/// This tool opens a database file and makes it available for subsequent operations.
/// If `create` is true (default), the database will be created if it doesn't exist.
/// The first opened database becomes the default for operations that don't specify one.
pub struct OpenDatabaseTool;

impl Tool for OpenDatabaseTool {
    type Input = OpenDatabaseInput;

    fn name(&self) -> &str {
        "sqlite_open_database"
    }

    fn description(&self) -> &str {
        "Open or create a SQLite database file. The database becomes available for subsequent operations. If create=true (default), creates the database if it doesn't exist."
    }

    async fn execute(&self, input: Self::Input) -> Result<ToolResult, ToolError> {
        open(input.db_path, input.create).await
    }
}

/// Input for opening an existing database
#[derive(Debug, Deserialize, JsonSchema)]
pub struct OpenExistingDatabaseInput {
    /// Path of an existing database file
    pub db_path: PathBuf,
}

/// Tool for opening a SQLite database that already exists (SAFE)
///
/// This is the variant of [`OpenDatabaseTool`] in
/// [`read_only_tools()`](crate::sqlite::read_only_tools). It has the same name,
/// but never creates a file or directory.
pub struct OpenExistingDatabaseTool;

impl Tool for OpenExistingDatabaseTool {
    type Input = OpenExistingDatabaseInput;

    fn name(&self) -> &str {
        "sqlite_open_database"
    }

    fn description(&self) -> &str {
        "Open an existing SQLite database file. The database becomes available for subsequent operations."
    }

    async fn execute(&self, input: Self::Input) -> Result<ToolResult, ToolError> {
        open(input.db_path, false).await
    }
}

async fn open(path: PathBuf, create: bool) -> Result<ToolResult, ToolError> {
    let db_name = tokio::task::spawn_blocking(move || DATABASE_MANAGER.open(&path, create))
        .await
        .map_err(|e| ToolError::Custom(format!("Task join error: {}", e)))??;

    Ok(ToolResult::Json(serde_json::json!({
        "status": "success",
        "database": db_name,
        "message": format!("Database opened successfully: {}", db_name)
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[tokio::test]
    async fn test_open_database_create() {
        let temp_dir = TempDir::new().unwrap();
        let db_path = temp_dir.path().join("new_test.db");

        let tool = OpenDatabaseTool;
        let input = OpenDatabaseInput {
            db_path: db_path.clone(),
            create: true,
        };

        let result = tool.execute(input).await;
        assert!(result.is_ok());

        // Verify file was created
        assert!(db_path.exists());

        // Clean up only this database
        let key = db_path
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .to_string();
        let _ = DATABASE_MANAGER.close(&key);
    }

    #[tokio::test]
    async fn test_open_database_no_create_missing() {
        let temp_dir = TempDir::new().unwrap();
        let db_path = temp_dir.path().join("nonexistent.db");

        let tool = OpenDatabaseTool;
        let input = OpenDatabaseInput {
            db_path,
            create: false,
        };

        let result = tool.execute(input).await;
        assert!(result.is_err());
        // No cleanup needed - database was never opened
    }

    #[test]
    fn test_tool_metadata() {
        let tool = OpenDatabaseTool;
        assert_eq!(tool.name(), "sqlite_open_database");
        assert!(!tool.description().is_empty());
    }

    #[tokio::test]
    async fn test_open_existing_does_not_create() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("new").join("test.db");

        let input = OpenExistingDatabaseInput {
            db_path: path.clone(),
        };
        assert!(OpenExistingDatabaseTool.execute(input).await.is_err());
        assert!(!path.parent().unwrap().exists());

        let path = dir.path().join("existing.db");
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch("CREATE TABLE t (id INTEGER)")
            .unwrap();
        let input = OpenExistingDatabaseInput { db_path: path };
        assert!(OpenExistingDatabaseTool.execute(input).await.is_ok());
    }
}
