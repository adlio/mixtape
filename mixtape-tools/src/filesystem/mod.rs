//! Filesystem tools with path traversal protection.
//!
//! All tools in this module operate within a configured `base_path` directory,
//! preventing access to files outside this boundary. This security model protects
//! against directory traversal attacks where malicious input like `../../../etc/passwd`
//! attempts to escape the intended directory.
//!
//! # Security Model
//!
//! Every file operation validates paths using [`validate_path`] before execution:
//!
//! - Paths are resolved relative to `base_path` (or used directly if absolute)
//! - The resolved path is canonicalized to eliminate `..`, `.`, and symlinks
//! - The canonical path must start with the canonical `base_path`
//! - For non-existent paths, the nearest existing ancestor is validated instead, and
//!   `..` is rejected in the part that does not exist
//! - Broken symlinks are rejected, because writing to one creates its target
//!
//! This means symlinks that point outside `base_path` are rejected, and crafted
//! paths like `subdir/../../../etc/passwd` are caught after canonicalization.
//!
//! # Defense in Depth
//!
//! Path validation provides **guardrails for AI agents**, not a complete security
//! boundary. Error messages intentionally include path details to help agents
//! understand and correct invalid requests.
//!
//! For production deployments with untrusted input, use defense in depth:
//!
//! - **Docker isolation**: Run tools in containers with only necessary directories mounted
//! - **OS-level permissions**: Use a dedicated user with minimal filesystem access
//! - **Network isolation**: Restrict container network access where possible
//!
//! These tools are one layer in a security stack, not a standalone sandbox.
//!
//! # Available Tools
//!
//! | Tool | Description |
//! |------|-------------|
//! | [`ReadFileTool`] | Read file contents with optional offset/limit |
//! | [`ReadMultipleFilesTool`] | Read multiple files concurrently |
//! | [`WriteFileTool`] | Write or append to files |
//! | [`CreateDirectoryTool`] | Create directories (including parents) |
//! | [`ListDirectoryTool`] | List directory contents recursively |
//! | [`MoveFileTool`] | Move or rename files and directories |
//! | [`FileInfoTool`] | Get file metadata (size, timestamps, type) |
//!
//! # Building Custom Tools
//!
//! Use [`validate_path`] when building your own filesystem tools:
//!
//! ```
//! use mixtape_tools::filesystem::validate_path;
//! use std::path::Path;
//!
//! let base = Path::new("/app/data");
//! let user_input = Path::new("../etc/passwd");
//!
//! // This will return an error because the path escapes base
//! assert!(validate_path(base, user_input).is_err());
//! ```

mod create_directory;
mod file_info;
mod list_directory;
mod move_file;
mod read_file;
mod read_multiple_files;
mod write_file;

pub use create_directory::CreateDirectoryTool;
pub use file_info::FileInfoTool;
pub use list_directory::ListDirectoryTool;
pub use move_file::MoveFileTool;
pub use read_file::ReadFileTool;
pub use read_multiple_files::ReadMultipleFilesTool;
pub use write_file::WriteFileTool;

use mixtape_core::tool::{box_tool, DynTool};
use mixtape_core::ToolError;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// Validates that a path is within the base directory, preventing directory traversal attacks.
///
/// This function is the security foundation for all filesystem tools. It ensures that
/// user-provided paths cannot escape the configured base directory, even when using
/// tricks like `..` components, absolute paths, or symlinks.
///
/// # Arguments
///
/// * `base_path` - The root directory that all paths must stay within
/// * `target_path` - The user-provided path to validate (relative or absolute)
///
/// # Returns
///
/// * `Ok(PathBuf)` - The validated path. The part that exists is canonicalized, and any
///   names that don't exist yet are appended to it
/// * `Err(ToolError::PathValidation)` - If the path escapes the base directory
///
/// # Security Properties
///
/// - **Symlink resolution**: Symlinks are resolved via canonicalization, so a symlink
///   pointing outside `base_path` will be rejected. Broken symlinks are always rejected
/// - **Parent traversal**: Paths like `foo/../../../etc` are caught after canonicalization
/// - **Absolute paths**: Absolute paths outside `base_path` are rejected
/// - **Non-existent paths**: For paths that don't exist yet (e.g., for write operations),
///   the nearest existing ancestor is validated instead. `..` is rejected after a
///   directory that doesn't exist
///
/// # Example
///
/// ```
/// use mixtape_tools::filesystem::validate_path;
/// use std::path::Path;
///
/// let base = Path::new("/home/user/documents");
///
/// // Relative path within base - OK
/// let result = validate_path(base, Path::new("report.txt"));
/// // Returns Ok with resolved path
///
/// // Traversal attempt - REJECTED
/// let result = validate_path(base, Path::new("../../../etc/passwd"));
/// assert!(result.is_err());
///
/// // Absolute path outside base - REJECTED
/// let result = validate_path(base, Path::new("/etc/passwd"));
/// assert!(result.is_err());
/// ```
pub fn validate_path(base_path: &Path, target_path: &Path) -> Result<PathBuf, ToolError> {
    let canonical_base = base_path.canonicalize().map_err(|e| {
        ToolError::PathValidation(format!(
            "Failed to canonicalize base path '{}': {}",
            base_path.display(),
            e
        ))
    })?;

    // An absolute target replaces the base here; the checks below still apply to it.
    let full_path = canonical_base.join(target_path);

    // Walk up to the nearest ancestor that exists, collecting the names that don't.
    // `symlink_metadata` is used instead of `exists` because `exists` is false for a
    // dangling symlink, and a write would follow that link.
    let mut existing = full_path.as_path();
    let mut missing = Vec::new();
    while let Err(e) = existing.symlink_metadata() {
        if !matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) {
            return Err(ToolError::PathValidation(format!(
                "Failed to check '{}': {}",
                existing.display(),
                e
            )));
        }

        // `file_name` is `None` for `..`. What `..` means below a missing directory
        // changes once that directory is created, so it can't be checked up front.
        let (Some(name), Some(parent)) = (existing.file_name(), existing.parent()) else {
            return Err(ToolError::PathValidation(format!(
                "Invalid path '{}': '..' cannot follow a directory that does not exist",
                target_path.display()
            )));
        };
        missing.push(name);
        existing = parent;
    }

    let canonical = existing.canonicalize().map_err(|e| {
        ToolError::PathValidation(format!(
            "Failed to canonicalize '{}' (it may be a broken symlink): {}",
            existing.display(),
            e
        ))
    })?;

    if !canonical.starts_with(&canonical_base) {
        return Err(ToolError::PathValidation(format!(
            "Path '{}' escapes base directory '{}' (resolved to '{}')",
            target_path.display(),
            canonical_base.display(),
            canonical.display()
        )));
    }

    let mut resolved = canonical;
    resolved.extend(missing.into_iter().rev());
    Ok(resolved)
}

/// Returns all read-only filesystem tools
///
/// These tools can read and inspect files but cannot modify the filesystem.
pub fn read_only_tools() -> Vec<Box<dyn DynTool>> {
    vec![
        box_tool(ReadFileTool::default()),
        box_tool(ReadMultipleFilesTool::default()),
        box_tool(ListDirectoryTool::default()),
        box_tool(FileInfoTool::default()),
    ]
}

/// Returns all mutative filesystem tools
///
/// These tools can modify the filesystem by writing, creating, or moving files.
pub fn mutative_tools() -> Vec<Box<dyn DynTool>> {
    vec![
        box_tool(WriteFileTool::default()),
        box_tool(CreateDirectoryTool::default()),
        box_tool(MoveFileTool::default()),
    ]
}

/// Returns all filesystem tools
pub fn all_tools() -> Vec<Box<dyn DynTool>> {
    let mut tools = read_only_tools();
    tools.extend(mutative_tools());
    tools
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn test_validate_path_accepts_relative_path_to_existing_file() {
        let temp_dir = TempDir::new().unwrap();
        fs::write(temp_dir.path().join("test.txt"), "content").unwrap();

        let result = validate_path(temp_dir.path(), Path::new("test.txt"));
        assert!(result.is_ok());
        let path = result.unwrap();
        assert!(path.ends_with("test.txt"));
    }

    #[test]
    fn test_validate_path_accepts_relative_path_to_nonexistent_file() {
        let temp_dir = TempDir::new().unwrap();

        let result = validate_path(temp_dir.path(), Path::new("new_file.txt"));
        assert!(result.is_ok());
        let path = result.unwrap();
        assert!(path.ends_with("new_file.txt"));
    }

    #[test]
    fn test_validate_path_accepts_nested_nonexistent_path() {
        let temp_dir = TempDir::new().unwrap();
        fs::create_dir(temp_dir.path().join("subdir")).unwrap();

        let result = validate_path(temp_dir.path(), Path::new("subdir/new_file.txt"));
        assert!(result.is_ok());
    }

    #[test]
    fn test_validate_path_rejects_traversal_existing_file() {
        let temp_dir = TempDir::new().unwrap();
        let sibling_dir = TempDir::new().unwrap();
        fs::write(sibling_dir.path().join("secret.txt"), "secret").unwrap();

        // Try to escape via ..
        let evil_path = format!(
            "../{}/secret.txt",
            sibling_dir.path().file_name().unwrap().to_str().unwrap()
        );
        let result = validate_path(temp_dir.path(), Path::new(&evil_path));

        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(
            err.to_string().contains("escapes") || err.to_string().contains("Invalid"),
            "Error should mention path escape: {}",
            err
        );
    }

    #[test]
    fn test_validate_path_rejects_absolute_path_outside_base() {
        let temp_dir = TempDir::new().unwrap();
        let other_dir = TempDir::new().unwrap();
        fs::write(other_dir.path().join("file.txt"), "content").unwrap();

        let result = validate_path(temp_dir.path(), other_dir.path().join("file.txt").as_path());

        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("escapes"));
    }

    #[test]
    fn test_validate_path_accepts_absolute_path_inside_base() {
        let temp_dir = TempDir::new().unwrap();
        fs::write(temp_dir.path().join("file.txt"), "content").unwrap();

        let absolute_path = temp_dir.path().join("file.txt");
        let result = validate_path(temp_dir.path(), &absolute_path);

        assert!(result.is_ok());
    }

    #[test]
    fn test_validate_path_rejects_nonexistent_with_traversal() {
        let temp_dir = TempDir::new().unwrap();

        // Path doesn't exist but tries to escape
        let result = validate_path(temp_dir.path(), Path::new("../../../etc/shadow"));

        assert!(result.is_err());
    }

    #[test]
    fn test_validate_path_handles_symlink_inside_base() {
        let temp_dir = TempDir::new().unwrap();
        let real_file = temp_dir.path().join("real.txt");
        let symlink = temp_dir.path().join("link.txt");

        fs::write(&real_file, "content").unwrap();

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&real_file, &symlink).unwrap();

            let result = validate_path(temp_dir.path(), Path::new("link.txt"));
            assert!(result.is_ok(), "Symlink within base should be allowed");
        }
    }

    #[test]
    fn test_validate_path_rejects_symlink_escaping_base() {
        let temp_dir = TempDir::new().unwrap();
        let outside_dir = TempDir::new().unwrap();
        let outside_file = outside_dir.path().join("secret.txt");
        fs::write(&outside_file, "secret").unwrap();

        let symlink = temp_dir.path().join("escape_link.txt");

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside_file, &symlink).unwrap();

            let result = validate_path(temp_dir.path(), Path::new("escape_link.txt"));
            // After canonicalization, the symlink resolves outside base
            assert!(result.is_err(), "Symlink escaping base should be rejected");
        }
    }

    #[test]
    fn test_validate_path_deep_nesting() {
        let temp_dir = TempDir::new().unwrap();
        fs::create_dir_all(temp_dir.path().join("a/b/c/d/e")).unwrap();
        fs::write(temp_dir.path().join("a/b/c/d/e/deep.txt"), "deep").unwrap();

        let result = validate_path(temp_dir.path(), Path::new("a/b/c/d/e/deep.txt"));
        assert!(result.is_ok());
    }

    #[test]
    fn test_validate_path_dot_components() {
        let temp_dir = TempDir::new().unwrap();
        fs::create_dir(temp_dir.path().join("subdir")).unwrap();
        fs::write(temp_dir.path().join("subdir/file.txt"), "content").unwrap();

        // Path with . component
        let result = validate_path(temp_dir.path(), Path::new("./subdir/./file.txt"));
        assert!(result.is_ok());
    }

    #[test]
    fn test_validate_path_nonexistent_with_ancestor_escaping_base() {
        // This tests the branch at lines 71-75: when a non-existent path's
        // existing ancestor is outside the base directory
        let base_dir = TempDir::new().unwrap();
        let outside_dir = TempDir::new().unwrap();

        // Create a subdirectory outside base that will be our existing ancestor
        fs::create_dir(outside_dir.path().join("existing_subdir")).unwrap();

        // Try to access a non-existent file inside outside_dir using an absolute path
        // The file doesn't exist, but its ancestor (outside_dir/existing_subdir) does
        // and is outside base_dir
        let nonexistent_file = outside_dir.path().join("existing_subdir/new_file.txt");

        let result = validate_path(base_dir.path(), &nonexistent_file);

        assert!(
            result.is_err(),
            "Non-existent path with ancestor outside base should be rejected"
        );
        assert!(
            result.unwrap_err().to_string().contains("escapes"),
            "Error should mention path escape"
        );
    }

    #[test]
    fn test_validate_path_deeply_nested_nonexistent() {
        // Test deeply nested non-existent path where we walk up multiple levels
        let temp_dir = TempDir::new().unwrap();

        // Only the base exists, but we're trying to access deeply nested non-existent path
        let result = validate_path(temp_dir.path(), Path::new("a/b/c/d/e/f/g/new_file.txt"));

        // Should succeed because ancestor (temp_dir) is within base
        assert!(result.is_ok());
        let path = result.unwrap();
        assert!(path.ends_with("a/b/c/d/e/f/g/new_file.txt"));
    }

    #[test]
    fn test_validate_path_nonexistent_relative_traversal_to_outside() {
        // Test traversal that ends up with existing ancestor outside base
        let base_dir = TempDir::new().unwrap();
        let sibling_dir = TempDir::new().unwrap();

        // Create a subdir in sibling so it's the ancestor found
        fs::create_dir(sibling_dir.path().join("subdir")).unwrap();

        // Try: ../sibling_temp_name/subdir/nonexistent.txt
        // The existing ancestor will be sibling_dir/subdir which is outside base
        let evil_path = format!(
            "../{}/subdir/nonexistent.txt",
            sibling_dir.path().file_name().unwrap().to_str().unwrap()
        );

        let result = validate_path(base_dir.path(), Path::new(&evil_path));

        assert!(
            result.is_err(),
            "Traversal to outside ancestor should be rejected"
        );
    }

    #[test]
    fn test_validate_path_error_includes_path_details() {
        // Verify error messages include actionable details for debugging
        let temp_dir = TempDir::new().unwrap();
        let other_dir = TempDir::new().unwrap();
        fs::write(other_dir.path().join("file.txt"), "content").unwrap();

        let result = validate_path(temp_dir.path(), other_dir.path().join("file.txt").as_path());

        let err = result.unwrap_err();
        let err_msg = err.to_string();

        // Error should mention the attempted path
        assert!(
            err_msg.contains("file.txt"),
            "Error should include the target path: {}",
            err_msg
        );

        // Error should mention escaping
        assert!(
            err_msg.contains("escapes"),
            "Error should mention 'escapes': {}",
            err_msg
        );

        // Error should include "resolved to" showing the canonical path
        assert!(
            err_msg.contains("resolved to"),
            "Error should show resolved path: {}",
            err_msg
        );
    }

    #[test]
    fn test_validate_path_rejects_parent_dir_after_missing_dir() {
        let root = TempDir::new().unwrap();
        let base = root.path().join("base");
        fs::create_dir(&base).unwrap();
        fs::write(root.path().join("victim.txt"), "original").unwrap();

        for path in [
            "missing/../../victim.txt",
            "missing/../../new.txt",
            "missing/../../new_dir/new.txt",
            "missing/..",
            "missing/../inside.txt",
        ] {
            assert!(
                validate_path(&base, Path::new(path)).is_err(),
                "{path} should be rejected"
            );
            assert!(
                validate_path(&base, &base.join(path)).is_err(),
                "absolute {path} should be rejected"
            );
        }
    }

    #[test]
    fn test_validate_path_resolves_parent_dir_after_existing_dir() {
        let temp_dir = TempDir::new().unwrap();
        fs::create_dir(temp_dir.path().join("subdir")).unwrap();

        let path = validate_path(temp_dir.path(), Path::new("subdir/../new.txt")).unwrap();

        assert_eq!(
            path,
            temp_dir.path().canonicalize().unwrap().join("new.txt")
        );
    }

    #[cfg(unix)]
    #[test]
    fn test_validate_path_rejects_broken_symlinks() {
        let root = TempDir::new().unwrap();
        let base = root.path().join("base");
        fs::create_dir(&base).unwrap();
        std::os::unix::fs::symlink(root.path().join("absent"), base.join("link")).unwrap();

        assert!(validate_path(&base, Path::new("link")).is_err());
        assert!(validate_path(&base, Path::new("link/new.txt")).is_err());
    }

    /// Runs the tools that create files with paths that used to leave the base directory.
    #[tokio::test]
    async fn test_tools_cannot_write_outside_base() {
        use mixtape_core::Tool;
        use serde_json::json;

        async fn run<T: Tool>(tool: T, input: serde_json::Value) {
            let input = serde_json::from_value(input).unwrap();
            assert!(tool.execute(input).await.is_err());
        }

        let root = TempDir::new().unwrap();
        let base = root.path().join("base");
        fs::create_dir(&base).unwrap();
        let victim = root.path().join("victim.txt");
        fs::write(&victim, "original").unwrap();
        fs::write(base.join("inside.txt"), "inside").unwrap();

        let write = || WriteFileTool::with_base_path(base.clone());
        let create = || CreateDirectoryTool::with_base_path(base.clone());
        let mv = || MoveFileTool::with_base_path(base.clone());

        run(
            write(),
            json!({"path": "missing/../../victim.txt", "content": "changed"}),
        )
        .await;
        run(
            write(),
            json!({"path": "missing/../../new.txt", "content": "new"}),
        )
        .await;
        run(create(), json!({"path": "missing/../../new_dir"})).await;
        run(
            mv(),
            json!({"source": "inside.txt", "destination": "missing/../../moved.txt"}),
        )
        .await;
        run(
            mv(),
            json!({"source": "missing/../../victim.txt", "destination": "stolen.txt"}),
        )
        .await;

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.path().join("created.txt"), base.join("link")).unwrap();
            run(write(), json!({"path": "link", "content": "new"})).await;
        }

        assert_eq!(fs::read_to_string(&victim).unwrap(), "original");
        assert!(base.join("inside.txt").exists());
        let mut names: Vec<_> = fs::read_dir(root.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        assert_eq!(names, ["base", "victim.txt"]);
    }
}
