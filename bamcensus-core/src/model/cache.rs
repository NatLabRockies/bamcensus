use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Policy controlling how disk cache entries are read and written.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum CachePolicy {
    /// Read from cache when a fresh entry exists; otherwise fetch and populate cache.
    #[default]
    Use,
    /// Ignore existing cached entries, fetch fresh data, and overwrite the cache entry.
    Refresh,
    /// Bypass the disk cache completely (neither read nor write).
    Disabled,
}

/// Configuration for local disk caching across `bamcensus` crates.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct CacheConfig {
    /// Optional cache root directory override.
    ///
    /// When `None`, resolves `BAMCENSUS_CACHE_DIR` or falls back to
    /// `~/.cache/bamcensus` (`%USERPROFILE%\.cache\bamcensus` on Windows).
    #[serde(default)]
    pub dir: Option<PathBuf>,
    /// Cache read/write policy.
    #[serde(default)]
    pub policy: CachePolicy,
    /// Optional maximum age in seconds for cached entries. `None` means entries never expire.
    #[serde(default)]
    pub max_age_secs: Option<u64>,
}
