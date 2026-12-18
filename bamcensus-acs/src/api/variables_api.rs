use crate::error::AcsError;
use crate::model::{constants, AcsType, AcsVariableRegistry};
use bamcensus_core::model::cache::CachePolicy;
use bamcensus_core::ops::cache::DiskCache;
use bamcensus_core::ops::http::{RetryClient, TransientError};
use reqwest::StatusCode;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Builds the Census `variables.json` URL for a given `(base_url, year, acs_type)`.
pub fn variables_url(base_url: Option<&str>, year: u64, acs_type: AcsType) -> String {
    let base = base_url
        .unwrap_or(constants::BASE_URL)
        .trim_end_matches('/');
    format!(
        "{base}/{year}/acs/{}/variables.json",
        acs_type.to_directory_name()
    )
}

fn source_tag(base_url: Option<&str>) -> String {
    let normalized = base_url
        .unwrap_or(constants::BASE_URL)
        .trim_end_matches('/');
    if normalized == constants::BASE_URL.trim_end_matches('/') {
        return String::from("census_gov");
    }
    let digest = Sha256::digest(normalized.as_bytes());
    let short_hex: String = digest.iter().take(6).map(|b| format!("{b:02x}")).collect();
    format!("custom_{short_hex}")
}

/// Resolves the local cache path for a `(base_url, year, acs_type)` variable index.
pub fn variables_cache_path(
    cache: &DiskCache,
    base_url: Option<&str>,
    year: u64,
    acs_type: AcsType,
) -> Option<PathBuf> {
    let rel = format!(
        "{}/{year}/{}/variables.index.json",
        source_tag(base_url),
        acs_type.to_directory_name()
    );
    cache.resolve_path("acs", Path::new(&rel))
}

/// Loads the [`AcsVariableRegistry`] from the default [`DiskCache`] if fresh,
/// otherwise fetches `variables.json` from the Census API and caches the compact index.
pub async fn load_or_fetch_variables(
    client: &RetryClient,
    base_url: Option<&str>,
    year: u64,
    acs_type: AcsType,
) -> Result<AcsVariableRegistry, AcsError> {
    load_or_fetch_variables_with_cache(client, &DiskCache::default(), base_url, year, acs_type)
        .await
}

/// Loads the [`AcsVariableRegistry`] using the supplied [`DiskCache`], fetching and
/// indexing `variables.json` on a cache miss or when refresh is requested.
pub async fn load_or_fetch_variables_with_cache(
    client: &RetryClient,
    cache: &DiskCache,
    base_url: Option<&str>,
    year: u64,
    acs_type: AcsType,
) -> Result<AcsVariableRegistry, AcsError> {
    let cache_path = variables_cache_path(cache, base_url, year, acs_type);
    let mut replace_existing = false;

    if let Some(path) = &cache_path {
        if cache.is_fresh(path) {
            match fs::read(path) {
                Ok(bytes) => match serde_json::from_slice::<AcsVariableRegistry>(&bytes) {
                    Ok(registry)
                        if registry.version == AcsVariableRegistry::CURRENT_INDEX_VERSION
                            && registry.year == year
                            && registry.acs_type == acs_type =>
                    {
                        log::debug!("using cached ACS variable index {}", path.display());
                        return Ok(registry);
                    }
                    Ok(_) => {
                        log::warn!(
                            "cached ACS variable index {} has mismatched metadata/version; refreshing",
                            path.display()
                        );
                        replace_existing = true;
                    }
                    Err(e) => {
                        log::warn!(
                            "failed to parse cached ACS variable index {}: {e}; refreshing",
                            path.display()
                        );
                        replace_existing = true;
                    }
                },
                Err(e) => {
                    log::warn!(
                        "failed to read cached ACS variable index {}: {e}; refreshing",
                        path.display()
                    );
                    replace_existing = true;
                }
            }
        }
    }

    let url = variables_url(base_url, year, acs_type);
    let registry = fetch_variables(client, &url, year, acs_type).await?;

    if let Some(path) = &cache_path {
        if let Err(e) = write_registry_cache(cache, path, &registry, replace_existing) {
            match cache.config().policy {
                CachePolicy::Refresh => return Err(e),
                CachePolicy::Use | CachePolicy::Disabled => {
                    log::warn!(
                        "failed to write cached ACS variable index {}: {e}; continuing without caching",
                        path.display()
                    );
                }
            }
        }
    }

    Ok(registry)
}

async fn fetch_variables(
    client: &RetryClient,
    url: &str,
    year: u64,
    acs_type: AcsType,
) -> Result<AcsVariableRegistry, AcsError> {
    let bytes = client
        .retry_transient(|| async {
            let response = client.inner().get(url).send().await.map_err(|source| {
                TransientError::Transient(AcsError::HttpMiddleware {
                    url: url.to_string(),
                    source,
                })
            })?;
            let status_code = response.status();
            if status_code == StatusCode::NOT_FOUND || status_code == StatusCode::GONE {
                return Err(TransientError::Permanent(AcsError::DatasetUnavailable {
                    year,
                    acs_type,
                    url: url.to_string(),
                }));
            }
            if status_code == StatusCode::TOO_MANY_REQUESTS
                || status_code == StatusCode::REQUEST_TIMEOUT
                || status_code.is_server_error()
            {
                return Err(TransientError::Transient(AcsError::HttpStatus {
                    url: url.to_string(),
                    status: status_code.as_u16(),
                }));
            }
            match response.error_for_status() {
                Err(source) => Err(TransientError::Permanent(AcsError::Http {
                    url: url.to_string(),
                    source,
                })),
                Ok(r) if r.status() == StatusCode::NO_CONTENT => {
                    Err(TransientError::Permanent(AcsError::NoContent {
                        url: url.to_string(),
                    }))
                }
                Ok(res) => res.bytes().await.map_err(|source| {
                    TransientError::Transient(AcsError::Http {
                        url: url.to_string(),
                        source,
                    })
                }),
            }
        })
        .await?;

    AcsVariableRegistry::from_census_json(year, acs_type, &bytes, url)
}

fn write_registry_cache(
    cache: &DiskCache,
    cache_path: &Path,
    registry: &AcsVariableRegistry,
    replace_existing: bool,
) -> Result<(), AcsError> {
    let encoded = serde_json::to_vec(registry).map_err(|source| AcsError::Io {
        context: format!(
            "failure serializing ACS variable index for {}",
            cache_path.display()
        ),
        source: std::io::Error::new(std::io::ErrorKind::InvalidData, source),
    })?;
    let mut temp = cache
        .prepare_temp_file(cache_path, ".variables-", ".index.json.part")
        .map_err(|source| AcsError::Io {
            context: format!(
                "failure preparing temporary ACS variable index for {}",
                cache_path.display()
            ),
            source,
        })?;
    temp.write_all(&encoded).map_err(|source| AcsError::Io {
        context: format!(
            "failure writing temporary ACS variable index for {}",
            cache_path.display()
        ),
        source,
    })?;
    temp.flush().map_err(|source| AcsError::Io {
        context: format!(
            "failure flushing temporary ACS variable index for {}",
            cache_path.display()
        ),
        source,
    })?;
    let publish_result = if replace_existing {
        cache.replace_temp_file(temp, cache_path)
    } else {
        cache.persist_temp_file(temp, cache_path)
    };
    publish_result.map_err(|source| AcsError::Io {
        context: format!(
            "failure publishing cached ACS variable index {}",
            cache_path.display()
        ),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use bamcensus_core::model::cache::CacheConfig;
    use bamcensus_core::ops::http::RetryConfig;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tempfile::TempDir;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpListener;

    const VARIABLES_FIXTURE: &str = r#"{
      "variables": {
        "NAME": {
          "label": "Geographic Area Name",
          "concept": "Geography",
          "predicateType": "string",
          "group": "N/A"
        },
        "B01001_001E": {
          "label": "Estimate!!Total:",
          "concept": "Sex by Age",
          "predicateType": "int",
          "group": "B01001"
        }
      }
    }"#;

    #[test]
    fn cache_paths_do_not_collide_across_year_type_or_base_url() {
        let dir = TempDir::new().unwrap();
        let cache = DiskCache::new(CacheConfig {
            dir: Some(dir.path().to_path_buf()),
            policy: CachePolicy::Use,
            max_age_secs: None,
        });

        let p1 = variables_cache_path(&cache, None, 2022, AcsType::OneYear).unwrap();
        let p2 = variables_cache_path(&cache, None, 2022, AcsType::FiveYear).unwrap();
        let p3 = variables_cache_path(&cache, None, 2023, AcsType::FiveYear).unwrap();
        let p4 = variables_cache_path(
            &cache,
            Some("http://localhost:8080/data"),
            2022,
            AcsType::FiveYear,
        )
        .unwrap();

        assert_ne!(p1, p2);
        assert_ne!(p2, p3);
        assert_ne!(p2, p4);
    }

    #[tokio::test]
    async fn fetches_once_then_uses_local_index_cache() -> Result<(), Box<dyn std::error::Error>> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let base_url = format!("http://{}", listener.local_addr()?);
        let hits = Arc::new(AtomicUsize::new(0));
        let server_hits = hits.clone();

        let server = tokio::spawn(async move {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            server_hits.fetch_add(1, Ordering::SeqCst);
            let mut reader = BufReader::new(&mut socket);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) if line == "\r\n" => break,
                    Ok(_) => {}
                }
            }
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                VARIABLES_FIXTURE.len(),
                VARIABLES_FIXTURE
            );
            let _ = socket.write_all(response.as_bytes()).await;
            let _ = socket.shutdown().await;
        });

        let dir = TempDir::new()?;
        let cache = DiskCache::new(CacheConfig {
            dir: Some(dir.path().to_path_buf()),
            policy: CachePolicy::Use,
            max_age_secs: None,
        });
        let client = RetryClient::new(RetryConfig::Disabled);

        let first = load_or_fetch_variables_with_cache(
            &client,
            &cache,
            Some(&base_url),
            2023,
            AcsType::FiveYear,
        )
        .await?;
        server.await?;
        assert!(first.is_valid_get_variable("B01001_001E"));
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Second call must read from the cached index without hitting the server.
        let second = load_or_fetch_variables_with_cache(
            &client,
            &cache,
            Some(&base_url),
            2023,
            AcsType::FiveYear,
        )
        .await?;
        assert_eq!(first, second);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        Ok(())
    }

    #[tokio::test]
    async fn returns_dataset_unavailable_on_404_without_caching(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let base_url = format!("http://{}", listener.local_addr()?);
        let server = tokio::spawn(async move {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let mut reader = BufReader::new(&mut socket);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) if line == "\r\n" => break,
                    Ok(_) => {}
                }
            }
            let _ = socket
                .write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await;
            let _ = socket.shutdown().await;
        });

        let dir = TempDir::new()?;
        let cache = DiskCache::new(CacheConfig {
            dir: Some(dir.path().to_path_buf()),
            policy: CachePolicy::Use,
            max_age_secs: None,
        });
        let client = RetryClient::new(RetryConfig::Disabled);

        let err = load_or_fetch_variables_with_cache(
            &client,
            &cache,
            Some(&base_url),
            2020,
            AcsType::OneYear,
        )
        .await
        .unwrap_err();
        server.await?;

        assert!(matches!(
            err,
            AcsError::DatasetUnavailable {
                year: 2020,
                acs_type: AcsType::OneYear,
                ..
            }
        ));
        let cache_path =
            variables_cache_path(&cache, Some(&base_url), 2020, AcsType::OneYear).unwrap();
        assert!(!cache_path.exists());
        Ok(())
    }

    async fn spawn_variables_fixture_server(
    ) -> Result<(String, tokio::task::JoinHandle<()>), Box<dyn std::error::Error>> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let base_url = format!("http://{}", listener.local_addr()?);
        let server = tokio::spawn(async move {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let mut reader = BufReader::new(&mut socket);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) if line == "\r\n" => break,
                    Ok(_) => {}
                }
            }
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                VARIABLES_FIXTURE.len(),
                VARIABLES_FIXTURE
            );
            let _ = socket.write_all(response.as_bytes()).await;
            let _ = socket.shutdown().await;
        });
        Ok((base_url, server))
    }

    #[tokio::test]
    async fn use_policy_returns_registry_when_cache_write_fails(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (base_url, server) = spawn_variables_fixture_server().await?;
        let dir = TempDir::new()?;
        let blocking_file = dir.path().join("unwritable-cache-root");
        fs::write(&blocking_file, b"not a directory")?;

        let cache = DiskCache::new(CacheConfig {
            dir: Some(blocking_file),
            policy: CachePolicy::Use,
            max_age_secs: None,
        });
        let client = RetryClient::new(RetryConfig::Disabled);

        let registry = load_or_fetch_variables_with_cache(
            &client,
            &cache,
            Some(&base_url),
            2023,
            AcsType::FiveYear,
        )
        .await?;
        server.await?;

        assert!(registry.is_valid_get_variable("B01001_001E"));
        Ok(())
    }

    #[tokio::test]
    async fn refresh_policy_propagates_error_when_cache_write_fails(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (base_url, server) = spawn_variables_fixture_server().await?;
        let dir = TempDir::new()?;
        let blocking_file = dir.path().join("unwritable-cache-root");
        fs::write(&blocking_file, b"not a directory")?;

        let cache = DiskCache::new(CacheConfig {
            dir: Some(blocking_file),
            policy: CachePolicy::Refresh,
            max_age_secs: None,
        });
        let client = RetryClient::new(RetryConfig::Disabled);

        let err = load_or_fetch_variables_with_cache(
            &client,
            &cache,
            Some(&base_url),
            2023,
            AcsType::FiveYear,
        )
        .await
        .unwrap_err();
        server.await?;

        assert!(matches!(err, AcsError::Io { .. }));
        Ok(())
    }

    #[tokio::test]
    async fn use_policy_replaces_corrupt_or_mismatched_cache_entry(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (base_url, server) = spawn_variables_fixture_server().await?;
        let dir = TempDir::new()?;
        let cache = DiskCache::new(CacheConfig {
            dir: Some(dir.path().to_path_buf()),
            policy: CachePolicy::Use,
            max_age_secs: None,
        });
        let cache_path =
            variables_cache_path(&cache, Some(&base_url), 2023, AcsType::FiveYear).unwrap();
        fs::create_dir_all(cache_path.parent().unwrap())?;
        fs::write(&cache_path, b"{not valid json")?;

        let client = RetryClient::new(RetryConfig::Disabled);
        let first = load_or_fetch_variables_with_cache(
            &client,
            &cache,
            Some(&base_url),
            2023,
            AcsType::FiveYear,
        )
        .await?;
        server.await?;
        assert!(first.is_valid_get_variable("B01001_001E"));

        // Repaired cache must now be readable without hitting the server (server already exited).
        let cached = load_or_fetch_variables_with_cache(
            &client,
            &cache,
            Some(&base_url),
            2023,
            AcsType::FiveYear,
        )
        .await?;
        assert_eq!(first, cached);
        Ok(())
    }
}
