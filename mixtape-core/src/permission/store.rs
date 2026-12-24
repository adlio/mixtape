//! Grant storage trait and implementations.

use super::grant::{Grant, Scope};
use async_trait::async_trait;
use std::collections::HashMap;
use std::fs::OpenOptions;
#[cfg(unix)]
use std::fs::Permissions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

/// Errors that can occur in grant store operations.
#[derive(Debug, thiserror::Error)]
pub enum GrantStoreError {
    /// Failed to read grants from storage.
    #[error("Failed to read grants: {0}")]
    Read(String),

    /// Failed to write grants to storage.
    #[error("Failed to write grants: {0}")]
    Write(String),

    /// IO error during storage operations.
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    /// JSON serialization/deserialization error.
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

/// Trait for grant storage implementations.
///
/// Stores persist grants for later retrieval. Implementations handle
/// the mechanics of saving and loading grants.
#[async_trait]
pub trait GrantStore: Send + Sync {
    /// Save a grant to storage.
    ///
    /// Stores that outlive the process must not write grants with
    /// [`Scope::Session`] to storage.
    async fn save(&self, grant: Grant) -> Result<(), GrantStoreError>;

    /// Load all grants for a specific tool.
    async fn load(&self, tool: &str) -> Result<Vec<Grant>, GrantStoreError>;

    /// Load all grants across all tools.
    async fn load_all(&self) -> Result<Vec<Grant>, GrantStoreError>;

    /// Remove a specific grant.
    ///
    /// Returns `true` if a grant was removed, `false` if not found.
    async fn delete(&self, tool: &str, params_hash: Option<&str>) -> Result<bool, GrantStoreError>;

    /// Clear all grants.
    async fn clear(&self) -> Result<(), GrantStoreError>;
}

/// In-memory grant store.
///
/// Grants are cleared when the process exits. This is the default store
/// used by the agent.
pub struct MemoryGrantStore {
    grants: RwLock<HashMap<String, Vec<Grant>>>,
}

impl MemoryGrantStore {
    /// Create a new empty memory store.
    pub fn new() -> Self {
        Self {
            grants: RwLock::new(HashMap::new()),
        }
    }

    /// Grant permission to use a tool (any parameters).
    ///
    /// Convenience method for `save(Grant::tool(name))`.
    pub async fn grant_tool(&self, tool: &str) -> Result<(), GrantStoreError> {
        self.save(Grant::tool(tool)).await
    }
}

impl Default for MemoryGrantStore {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl GrantStore for MemoryGrantStore {
    async fn save(&self, grant: Grant) -> Result<(), GrantStoreError> {
        let mut grants = self.grants.write().expect("RwLock poisoned");
        grants.entry(grant.tool.clone()).or_default().push(grant);
        Ok(())
    }

    async fn load(&self, tool: &str) -> Result<Vec<Grant>, GrantStoreError> {
        Ok(self
            .grants
            .read()
            .expect("RwLock poisoned")
            .get(tool)
            .cloned()
            .unwrap_or_default())
    }

    async fn load_all(&self) -> Result<Vec<Grant>, GrantStoreError> {
        Ok(self
            .grants
            .read()
            .expect("RwLock poisoned")
            .values()
            .flatten()
            .cloned()
            .collect())
    }

    async fn delete(&self, tool: &str, params_hash: Option<&str>) -> Result<bool, GrantStoreError> {
        let mut grants = self.grants.write().expect("RwLock poisoned");

        if let Some(tool_grants) = grants.get_mut(tool) {
            let original_len = tool_grants.len();
            tool_grants.retain(|g| g.params_hash.as_deref() != params_hash);
            Ok(tool_grants.len() < original_len)
        } else {
            Ok(false)
        }
    }

    async fn clear(&self) -> Result<(), GrantStoreError> {
        let mut grants = self.grants.write().expect("RwLock poisoned");
        grants.clear();
        Ok(())
    }
}

/// Write a file that only its owner can access.
fn write_private(path: &Path, contents: &str) -> std::io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // The file can exist with other permissions. Not every file system can change them.
        let _ = file.set_permissions(Permissions::from_mode(0o600));
    }
    file.write_all(contents.as_bytes())
}

/// File-based grant store.
///
/// Grants with [`Scope::Persistent`] are written to a JSON file, which is created
/// when the first one is stored. Grants with [`Scope::Session`], the default, are
/// kept in memory only. On Unix, only the file's owner can read and change it.
///
/// Session grants found in the file are ignored. Version 0.6.0 and earlier wrote
/// every grant to the file and labelled approvals from a prompt as session grants.
pub struct FileGrantStore {
    path: PathBuf,
    cache: RwLock<Option<HashMap<String, Vec<Grant>>>>,
}

impl FileGrantStore {
    /// Create a new file-based store at the given path.
    ///
    /// The file does not need to exist - it will be created when
    /// the first persistent grant is saved.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            cache: RwLock::new(None),
        }
    }

    /// Load grants from file into cache if not already loaded.
    fn ensure_loaded(&self) -> Result<(), GrantStoreError> {
        let mut cache = self.cache.write().expect("RwLock poisoned");
        if cache.is_some() {
            return Ok(());
        }

        let mut grants: HashMap<String, Vec<Grant>> = if self.path.exists() {
            let contents = std::fs::read_to_string(&self.path)?;
            if contents.trim().is_empty() {
                HashMap::new()
            } else {
                serde_json::from_str(&contents)?
            }
        } else {
            HashMap::new()
        };

        for tool_grants in grants.values_mut() {
            tool_grants.retain(|grant| grant.scope == Scope::Persistent);
        }

        *cache = Some(grants);
        Ok(())
    }

    /// Write the persistent grants in the cache to file.
    fn flush(&self) -> Result<(), GrantStoreError> {
        let cache = self.cache.read().expect("RwLock poisoned");
        if let Some(ref grants) = *cache {
            let persistent: HashMap<&str, Vec<&Grant>> = grants
                .iter()
                .map(|(tool, tool_grants)| {
                    let tool_grants = tool_grants
                        .iter()
                        .filter(|grant| grant.scope == Scope::Persistent)
                        .collect::<Vec<_>>();
                    (tool.as_str(), tool_grants)
                })
                .filter(|(_, tool_grants)| !tool_grants.is_empty())
                .collect();

            // Create parent directories if needed
            if let Some(parent) = self.path.parent() {
                if !parent.exists() {
                    std::fs::create_dir_all(parent)?;
                }
            }
            let json = serde_json::to_string_pretty(&persistent)?;
            write_private(&self.path, &json)?;
        }
        Ok(())
    }
}

#[async_trait]
impl GrantStore for FileGrantStore {
    async fn save(&self, grant: Grant) -> Result<(), GrantStoreError> {
        self.ensure_loaded()?;
        let scope = grant.scope;
        {
            let mut cache = self.cache.write().expect("RwLock poisoned");
            if let Some(ref mut grants) = *cache {
                grants.entry(grant.tool.clone()).or_default().push(grant);
            }
        }
        match scope {
            Scope::Session => Ok(()),
            Scope::Persistent => self.flush(),
        }
    }

    async fn load(&self, tool: &str) -> Result<Vec<Grant>, GrantStoreError> {
        self.ensure_loaded()?;
        let cache = self.cache.read().expect("RwLock poisoned");
        Ok(cache
            .as_ref()
            .and_then(|g| g.get(tool).cloned())
            .unwrap_or_default())
    }

    async fn load_all(&self) -> Result<Vec<Grant>, GrantStoreError> {
        self.ensure_loaded()?;
        let cache = self.cache.read().expect("RwLock poisoned");
        Ok(cache
            .as_ref()
            .map(|g| g.values().flatten().cloned().collect())
            .unwrap_or_default())
    }

    async fn delete(&self, tool: &str, params_hash: Option<&str>) -> Result<bool, GrantStoreError> {
        self.ensure_loaded()?;
        let removed = {
            let mut cache = self.cache.write().expect("RwLock poisoned");
            if let Some(ref mut grants) = *cache {
                if let Some(tool_grants) = grants.get_mut(tool) {
                    let original_len = tool_grants.len();
                    tool_grants.retain(|g| g.params_hash.as_deref() != params_hash);
                    tool_grants.len() < original_len
                } else {
                    false
                }
            } else {
                false
            }
        };
        if removed {
            self.flush()?;
        }
        Ok(removed)
    }

    async fn clear(&self) -> Result<(), GrantStoreError> {
        self.ensure_loaded()?;
        {
            let mut cache = self.cache.write().expect("RwLock poisoned");
            if let Some(ref mut grants) = *cache {
                grants.clear();
            }
        }
        self.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_memory_store_basic() {
        let store = MemoryGrantStore::new();

        // Initially empty
        assert!(store.load("test").await.unwrap().is_empty());
        assert!(store.load_all().await.unwrap().is_empty());

        // Save a grant
        store.save(Grant::tool("test")).await.unwrap();

        // Should be retrievable
        let grants = store.load("test").await.unwrap();
        assert_eq!(grants.len(), 1);
        assert_eq!(grants[0].tool, "test");

        // load_all should include it
        assert_eq!(store.load_all().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn test_memory_store_multiple_grants() {
        let store = MemoryGrantStore::new();

        store.save(Grant::tool("test")).await.unwrap();
        store.save(Grant::exact("test", "hash1")).await.unwrap();
        store.save(Grant::exact("test", "hash2")).await.unwrap();

        let grants = store.load("test").await.unwrap();
        assert_eq!(grants.len(), 3);
    }

    #[tokio::test]
    async fn test_memory_store_multiple_tools() {
        let store = MemoryGrantStore::new();

        store.save(Grant::tool("tool_a")).await.unwrap();
        store.save(Grant::tool("tool_b")).await.unwrap();

        assert_eq!(store.load("tool_a").await.unwrap().len(), 1);
        assert_eq!(store.load("tool_b").await.unwrap().len(), 1);
        assert_eq!(store.load_all().await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn test_memory_store_delete() {
        let store = MemoryGrantStore::new();

        store.save(Grant::tool("test")).await.unwrap();
        store.save(Grant::exact("test", "hash1")).await.unwrap();

        assert_eq!(store.load("test").await.unwrap().len(), 2);

        // Delete the exact grant
        let removed = store.delete("test", Some("hash1")).await.unwrap();
        assert!(removed);

        let grants = store.load("test").await.unwrap();
        assert_eq!(grants.len(), 1);
        assert!(grants[0].is_tool_wide());

        // Delete the tool-wide grant
        let removed = store.delete("test", None).await.unwrap();
        assert!(removed);
        assert!(store.load("test").await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn test_memory_store_delete_nonexistent() {
        let store = MemoryGrantStore::new();

        let removed = store.delete("test", None).await.unwrap();
        assert!(!removed);
    }

    #[tokio::test]
    async fn test_memory_store_clear() {
        let store = MemoryGrantStore::new();

        store.save(Grant::tool("a")).await.unwrap();
        store.save(Grant::tool("b")).await.unwrap();

        assert_eq!(store.load_all().await.unwrap().len(), 2);

        store.clear().await.unwrap();
        assert!(store.load_all().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn test_file_store_basic() {
        let temp_dir = tempfile::tempdir().unwrap();
        let path = temp_dir.path().join("grants.json");

        let store = FileGrantStore::new(&path);

        // Initially empty (file doesn't exist)
        assert!(store.load("test").await.unwrap().is_empty());

        // Save a grant
        store
            .save(Grant::tool("test").with_scope(Scope::Persistent))
            .await
            .unwrap();

        // File should exist now
        assert!(path.exists());

        // Should be retrievable
        let grants = store.load("test").await.unwrap();
        assert_eq!(grants.len(), 1);

        // Create new store instance to verify persistence
        let store2 = FileGrantStore::new(&path);
        let grants = store2.load("test").await.unwrap();
        assert_eq!(grants.len(), 1);
    }

    #[tokio::test]
    async fn test_file_store_creates_parent_dirs() {
        let temp_dir = tempfile::tempdir().unwrap();
        let path = temp_dir.path().join("nested/dir/grants.json");

        let store = FileGrantStore::new(&path);
        store
            .save(Grant::tool("test").with_scope(Scope::Persistent))
            .await
            .unwrap();

        assert!(path.exists());
    }

    #[tokio::test]
    async fn test_file_store_handles_empty_file() {
        let temp_dir = tempfile::tempdir().unwrap();
        let path = temp_dir.path().join("grants.json");

        // Create empty file
        std::fs::write(&path, "").unwrap();

        let store = FileGrantStore::new(&path);
        assert!(store.load("test").await.unwrap().is_empty());

        // Can still save
        store
            .save(Grant::tool("test").with_scope(Scope::Persistent))
            .await
            .unwrap();
        assert_eq!(store.load("test").await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn test_file_store_keeps_session_grants_out_of_file() {
        let temp_dir = tempfile::tempdir().unwrap();
        let path = temp_dir.path().join("grants.json");
        let store = FileGrantStore::new(&path);

        store.save(Grant::tool("session")).await.unwrap();
        assert!(!path.exists());

        // Writing a persistent grant must not write the session grant with it
        store
            .save(Grant::tool("persistent").with_scope(Scope::Persistent))
            .await
            .unwrap();
        assert_eq!(store.load("session").await.unwrap().len(), 1);

        let reopened = FileGrantStore::new(&path);
        assert!(reopened.load("session").await.unwrap().is_empty());
        assert_eq!(reopened.load("persistent").await.unwrap().len(), 1);
        assert!(!std::fs::read_to_string(&path).unwrap().contains("session"));
    }

    #[tokio::test]
    async fn test_file_store_ignores_session_grants_saved_by_0_6() {
        let temp_dir = tempfile::tempdir().unwrap();
        let path = temp_dir.path().join("grants.json");
        std::fs::write(
            &path,
            r#"{"shell": [
                {"tool": "shell", "params_hash": null, "scope": "Session", "created_at": "2026-01-01T00:00:00Z"},
                {"tool": "shell", "params_hash": "abc", "scope": "Persistent", "created_at": "2026-01-01T00:00:00Z"}
            ]}"#,
        )
        .unwrap();

        let grants = FileGrantStore::new(&path).load("shell").await.unwrap();

        assert_eq!(
            grants,
            [Grant::exact("shell", "abc").with_scope(Scope::Persistent)]
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn test_file_store_is_private() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let new = dir.path().join("new.json");
        let existing = dir.path().join("existing.json");
        std::fs::write(&existing, "{}").unwrap();
        std::fs::set_permissions(&existing, Permissions::from_mode(0o666)).unwrap();

        for path in [new, existing] {
            let store = FileGrantStore::new(&path);
            let grant = Grant::tool("echo").with_scope(Scope::Persistent);
            store.save(grant).await.unwrap();

            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
            let reopened = FileGrantStore::new(&path);
            assert_eq!(reopened.load("echo").await.unwrap().len(), 1);
        }
    }
}
