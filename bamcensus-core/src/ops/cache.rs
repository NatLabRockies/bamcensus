use crate::model::cache::{CacheConfig, CachePolicy};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use tempfile::NamedTempFile;

pub const CACHE_DIR_ENV_VAR: &str = "BAMCENSUS_CACHE_DIR";

/// Resolve the default `bamcensus` cache root directory from `BAMCENSUS_CACHE_DIR`
/// or the user's home directory (`~/.cache/bamcensus`).
pub fn default_cache_dir() -> Option<PathBuf> {
    std::env::var_os(CACHE_DIR_ENV_VAR)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .filter(|v| !v.is_empty())
                .map(|home| PathBuf::from(home).join(".cache").join("bamcensus"))
        })
}

/// Local disk cache helper backed by [`CacheConfig`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiskCache {
    config: CacheConfig,
}

impl DiskCache {
    pub fn new(config: CacheConfig) -> Self {
        Self { config }
    }

    pub fn config(&self) -> &CacheConfig {
        &self.config
    }

    /// Returns the active cache root directory, or `None` if caching is disabled
    /// or no cache directory can be resolved.
    pub fn root_dir(&self) -> Option<PathBuf> {
        if self.config.policy == CachePolicy::Disabled {
            return None;
        }
        self.config.dir.clone().or_else(default_cache_dir)
    }

    /// Resolves a namespaced path under the cache root (e.g. `tiger/...` or `acs/...`).
    pub fn resolve_path(&self, namespace: &str, relative: &Path) -> Option<PathBuf> {
        let root = self.root_dir()?;
        let rel_str = relative.to_string_lossy();
        let trimmed = rel_str.trim_start_matches(['/', '\\']);
        Some(root.join(namespace).join(trimmed))
    }

    /// Returns `true` if `cache_path` exists and satisfies the configured [`CachePolicy`] and TTL.
    pub fn is_fresh(&self, cache_path: &Path) -> bool {
        if self.config.policy != CachePolicy::Use || !cache_path.exists() {
            return false;
        }
        let Some(max_age_secs) = self.config.max_age_secs else {
            return true;
        };
        let Ok(metadata) = fs::metadata(cache_path) else {
            return false;
        };
        let Ok(modified) = metadata.modified() else {
            return false;
        };
        let Ok(age) = SystemTime::now().duration_since(modified) else {
            return false;
        };
        age <= Duration::from_secs(max_age_secs)
    }

    /// Creates parent directories if needed and allocates a temporary file in the same
    /// directory as `cache_path` for atomic publishing.
    pub fn prepare_temp_file(
        &self,
        cache_path: &Path,
        prefix: &str,
        suffix: &str,
    ) -> io::Result<NamedTempFile> {
        let parent = cache_path.parent().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "cache path has no parent directory: {}",
                    cache_path.display()
                ),
            )
        })?;
        fs::create_dir_all(parent)?;
        tempfile::Builder::new()
            .prefix(prefix)
            .suffix(suffix)
            .tempfile_in(parent)
    }

    /// Atomically publishes a populated temporary file to `cache_path`.
    ///
    /// Under [`CachePolicy::Use`], an existing entry is preserved only if it is still
    /// fresh; expired entries are atomically replaced.
    pub fn persist_temp_file(&self, temp: NamedTempFile, cache_path: &Path) -> io::Result<()> {
        match self.config.policy {
            CachePolicy::Disabled => Ok(()),
            CachePolicy::Refresh => temp.persist(cache_path).map(|_| ()).map_err(|e| e.error),
            CachePolicy::Use => match temp.persist_noclobber(cache_path) {
                Ok(_) => Ok(()),
                Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists || cache_path.exists() => {
                    if self.is_fresh(cache_path) {
                        Ok(())
                    } else {
                        e.file
                            .persist(cache_path)
                            .map(|_| ())
                            .map_err(|err| err.error)
                    }
                }
                Err(e) => Err(e.error),
            },
        }
    }

    /// Atomically publishes a populated temporary file to `cache_path`, replacing any
    /// existing entry even when [`CachePolicy::Use`] would otherwise consider it fresh
    /// (for example, after rejecting a corrupt or version-mismatched cached file).
    pub fn replace_temp_file(&self, temp: NamedTempFile, cache_path: &Path) -> io::Result<()> {
        match self.config.policy {
            CachePolicy::Disabled => Ok(()),
            CachePolicy::Refresh | CachePolicy::Use => {
                temp.persist(cache_path).map(|_| ()).map_err(|e| e.error)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::TempDir;

    #[test]
    fn disabled_policy_returns_no_root_or_fresh_entries() {
        let dir = TempDir::new().unwrap();
        let file = dir.path().join("tiger").join("sample.zip");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, b"ok").unwrap();

        let cache = DiskCache::new(CacheConfig {
            dir: Some(dir.path().to_path_buf()),
            policy: CachePolicy::Disabled,
            max_age_secs: None,
        });

        assert!(cache.root_dir().is_none());
        assert!(cache
            .resolve_path("tiger", Path::new("sample.zip"))
            .is_none());
        assert!(!cache.is_fresh(&file));
    }

    #[test]
    fn refresh_policy_treats_existing_file_as_stale_and_overwrites() {
        let dir = TempDir::new().unwrap();
        let cache_path = dir.path().join("acs").join("variables.index.json");
        fs::create_dir_all(cache_path.parent().unwrap()).unwrap();
        fs::write(&cache_path, b"old").unwrap();

        let cache = DiskCache::new(CacheConfig {
            dir: Some(dir.path().to_path_buf()),
            policy: CachePolicy::Refresh,
            max_age_secs: None,
        });

        assert!(!cache.is_fresh(&cache_path));
        let mut temp = cache
            .prepare_temp_file(&cache_path, ".acs-", ".part")
            .unwrap();
        temp.write_all(b"new").unwrap();
        cache.persist_temp_file(temp, &cache_path).unwrap();
        assert_eq!(fs::read(&cache_path).unwrap(), b"new");
    }

    #[test]
    fn resolve_path_strips_leading_slashes_and_namespaces() {
        let dir = TempDir::new().unwrap();
        let cache = DiskCache::new(CacheConfig {
            dir: Some(dir.path().to_path_buf()),
            policy: CachePolicy::Use,
            max_age_secs: None,
        });

        let resolved = cache
            .resolve_path("tiger", Path::new("/GENZ2020/shp/cb.zip"))
            .unwrap();
        assert_eq!(
            resolved,
            dir.path().join("tiger").join("GENZ2020/shp/cb.zip")
        );
    }

    #[test]
    fn use_policy_preserves_fresh_entry_but_replaces_expired_entry() {
        let dir = TempDir::new().unwrap();
        let cache_path = dir.path().join("acs").join("variables.index.json");
        fs::create_dir_all(cache_path.parent().unwrap()).unwrap();
        fs::write(&cache_path, b"existing-fresh").unwrap();

        // Fresh concurrent entry must not be clobbered.
        let fresh_cache = DiskCache::new(CacheConfig {
            dir: Some(dir.path().to_path_buf()),
            policy: CachePolicy::Use,
            max_age_secs: None,
        });
        let mut temp = fresh_cache
            .prepare_temp_file(&cache_path, ".acs-", ".part")
            .unwrap();
        temp.write_all(b"new-value").unwrap();
        fresh_cache.persist_temp_file(temp, &cache_path).unwrap();
        assert_eq!(fs::read(&cache_path).unwrap(), b"existing-fresh");

        // Expired entry must be atomically replaced.
        let expired_cache = DiskCache::new(CacheConfig {
            dir: Some(dir.path().to_path_buf()),
            policy: CachePolicy::Use,
            max_age_secs: Some(0),
        });
        std::thread::sleep(Duration::from_millis(20));
        assert!(!expired_cache.is_fresh(&cache_path));

        let mut temp = expired_cache
            .prepare_temp_file(&cache_path, ".acs-", ".part")
            .unwrap();
        temp.write_all(b"refreshed-value").unwrap();
        expired_cache.persist_temp_file(temp, &cache_path).unwrap();
        assert_eq!(fs::read(&cache_path).unwrap(), b"refreshed-value");
    }

    #[test]
    fn replace_temp_file_overwrites_fresh_entry_under_use_policy() {
        let dir = TempDir::new().unwrap();
        let cache_path = dir.path().join("acs").join("variables.index.json");
        fs::create_dir_all(cache_path.parent().unwrap()).unwrap();
        fs::write(&cache_path, b"corrupt-or-mismatched").unwrap();

        let cache = DiskCache::new(CacheConfig {
            dir: Some(dir.path().to_path_buf()),
            policy: CachePolicy::Use,
            max_age_secs: None,
        });
        assert!(cache.is_fresh(&cache_path));

        let mut temp = cache
            .prepare_temp_file(&cache_path, ".acs-", ".part")
            .unwrap();
        temp.write_all(b"repaired").unwrap();
        cache.replace_temp_file(temp, &cache_path).unwrap();
        assert_eq!(fs::read(&cache_path).unwrap(), b"repaired");
    }
}
