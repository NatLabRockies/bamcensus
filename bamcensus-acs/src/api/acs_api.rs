use crate::api::variables_api;
use crate::error::AcsError;
use crate::model::{AcsApiQueryParams, AcsType, AcsValue, AcsVariableRegistry, DeserializeGeoidFn};
use bamcensus_core::model::identifier::GeoIdentifier;
use bamcensus_core::ops::cache::DiskCache;
use bamcensus_core::ops::http::{RetryClient, TransientError};
use futures::{stream, StreamExt};
use itertools::Itertools;
use kdam::BarExt;
use reqwest::StatusCode;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const MAX_CONCURRENT_REQUESTS: usize = 8;

/// Validates all queries against cached or fetched Census `variables.json` metadata,
/// fetching each unique `(base_url, year, acs_type)` registry at most once.
pub async fn validate_queries(
    client: &RetryClient,
    queries: &[AcsApiQueryParams],
) -> Result<(), AcsError> {
    validate_queries_with_cache(client, &DiskCache::default(), queries).await
}

/// Validates all queries using the provided [`DiskCache`] for variable metadata.
pub async fn validate_queries_with_cache(
    client: &RetryClient,
    cache: &DiskCache,
    queries: &[AcsApiQueryParams],
) -> Result<(), AcsError> {
    let mut registries: HashMap<(Option<&str>, u64, AcsType), AcsVariableRegistry> = HashMap::new();
    for query in queries {
        let key = (query.base_url.as_deref(), query.year, query.acs_type);
        if let Some(registry) = registries.get(&key) {
            registry.validate(&query.get_query)?;
        } else {
            let registry = variables_api::load_or_fetch_variables_with_cache(
                client,
                cache,
                query.base_url.as_deref(),
                query.year,
                query.acs_type,
            )
            .await?;
            registry.validate(&query.get_query)?;
            registries.insert(key, registry);
        }
    }
    Ok(())
}

/// sets up a run of ACS queries, validating variables once per unique dataset before dispatching.
pub async fn batch_run(
    client: &RetryClient,
    queries: &[AcsApiQueryParams],
) -> Result<Vec<(GeoIdentifier, Vec<AcsValue>)>, AcsError> {
    batch_run_with_cache(client, &DiskCache::default(), queries).await
}

/// sets up a run of ACS queries using the provided [`DiskCache`] for variable validation.
pub async fn batch_run_with_cache(
    client: &RetryClient,
    cache: &DiskCache,
    queries: &[AcsApiQueryParams],
) -> Result<Vec<(GeoIdentifier, Vec<AcsValue>)>, AcsError> {
    validate_queries_with_cache(client, cache, queries).await?;

    let pb_builder = kdam::BarBuilder::default()
        .total(queries.len())
        .desc("ACS API calls");
    let pb = Arc::new(Mutex::new(
        pb_builder.build().map_err(AcsError::ProgressBar)?,
    ));

    let response = queries.iter().map(|params| {
        let pb = pb.clone();
        async move {
            let desc = params.build_url()?;
            let res = run_unvalidated(client, params).await;

            // update progress bar
            let mut pb_update = pb.lock().map_err(|e| {
                AcsError::ProgressBar(format!("failure aquiring progress bar mutex lock: {e}"))
            })?;
            pb_update
                .update(1)
                .map_err(|e| AcsError::ProgressBar(format!("failure on pb update: {e}")))?;

            pb_update.set_description(&desc);

            res
        }
    });
    let result = stream::iter(response)
        .buffer_unordered(MAX_CONCURRENT_REQUESTS)
        .collect::<Vec<_>>()
        .await
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .flatten()
        .collect_vec();

    eprintln!(); // terminate progress bar
    Ok(result)
}

/// sets up a run of an ACS query after validating its variables against `variables.json`.
pub async fn run(
    client: &RetryClient,
    query: &AcsApiQueryParams,
) -> Result<Vec<(GeoIdentifier, Vec<AcsValue>)>, AcsError> {
    run_with_cache(client, &DiskCache::default(), query).await
}

/// sets up a run of an ACS query using the provided [`DiskCache`] for variable validation.
pub async fn run_with_cache(
    client: &RetryClient,
    cache: &DiskCache,
    query: &AcsApiQueryParams,
) -> Result<Vec<(GeoIdentifier, Vec<AcsValue>)>, AcsError> {
    validate_queries_with_cache(client, cache, std::slice::from_ref(query)).await?;
    run_unvalidated(client, query).await
}

/// executes a single ACS query without running `variables.json` validation.
///
/// todo: this is faster than not parallel but we could probably do better if we
/// remove the awaits and let the coroutines do the work.
pub async fn run_unvalidated(
    client: &RetryClient,
    query: &AcsApiQueryParams,
) -> Result<Vec<(GeoIdentifier, Vec<AcsValue>)>, AcsError> {
    let url = query.build_url()?;

    let json = client
        .retry_transient(|| async {
            let response = client.inner().get(&url).send().await.map_err(|source| {
                TransientError::Transient(AcsError::HttpMiddleware {
                    url: url.clone(),
                    source,
                })
            })?;
            let status_code = response.status();
            if status_code == StatusCode::TOO_MANY_REQUESTS
                || status_code == StatusCode::REQUEST_TIMEOUT
                || status_code.is_server_error()
            {
                return Err(TransientError::Transient(AcsError::HttpStatus {
                    url: url.clone(),
                    status: status_code.as_u16(),
                }));
            }
            match response.error_for_status() {
                Err(source) => Err(TransientError::Permanent(AcsError::Http {
                    url: url.clone(),
                    source,
                })),
                Ok(r) if r.status() == StatusCode::NO_CONTENT => {
                    Err(TransientError::Permanent(AcsError::NoContent {
                        url: url.clone(),
                    }))
                }
                Ok(res) => {
                    let bytes = res.bytes().await.map_err(|source| {
                        TransientError::Transient(AcsError::Http {
                            url: url.clone(),
                            source,
                        })
                    })?;
                    serde_json::from_slice::<serde_json::Value>(&bytes).map_err(|source| {
                        TransientError::Permanent(AcsError::JsonParse {
                            url: url.clone(),
                            source,
                        })
                    })
                }
            }
        })
        .await?;

    // confirm the correct column names in the response arrays before deserializing
    validate_header(query, &json)?;

    let deserialize_fn = query.for_query.build_deserialize_geoid_fn();
    let n_for_cols = query.for_query.response_column_count();

    let result = json
        .as_array()
        .ok_or(AcsError::ResponseNotArray)?
        .iter()
        .skip(1) // skip the header!
        .map(move |row| deserialize(row, &query.get_query, n_for_cols, deserialize_fn.clone()))
        .collect::<Result<Vec<_>, AcsError>>()?;

    Ok(result)
}

fn validate_header(
    query: &AcsApiQueryParams,
    response: &serde_json::Value,
) -> Result<(), AcsError> {
    let expected = query.column_names();

    let header_json_opt = response
        .as_array()
        .and_then(|outer| outer.first())
        .and_then(|header| header.as_array());
    let header = match header_json_opt {
        None => Err(AcsError::MalformedHeader),
        Some(h) => h
            .iter()
            .map(|v| {
                v.as_str()
                    .ok_or_else(|| AcsError::HeaderValueNotString { value: v.clone() })
            })
            .collect::<Result<Vec<_>, AcsError>>(),
    }?;

    for (exp, found) in expected.iter().zip(&header) {
        if exp != found {
            let exp_str = expected.iter().join(",");
            let fnd_str = header.iter().join(",");
            return Err(AcsError::HeaderMismatch {
                expected: exp_str,
                found: fnd_str,
            });
        }
    }

    Ok(())
}

/// deserializes a row of JSON values returned from an ACS response.
/// the structure of ACS responses is a nested array, where the first
/// row is a header list, and each subsequent row is a set of values which
/// appear in the header ordering.
///
/// ```json
/// [
///     ["get_column_name_1","get_column_name_n","for_column_name_1","for_column_name_n"],
///     ["get_value_1","get_value_n","for_value_1","for_value_n"],
/// ]
/// ```
///
/// for a given row, this function will
///   1. turn all 'for' columns into a single Geoid instance (via the deserialize_fn)
///   2. for each 'get' column, create an AcsValue which pairs the get_column_name with
///      the corresponding get_value.
///
/// # Examples
///
/// this test mocks the case where a wildcard "county subdivision" query was run for each
/// county subdivision in Texas. the test query includes only the first row of that query
/// for 2020.
///
/// ```rust
/// use bamcensus_acs::api::acs_api::deserialize;
/// use bamcensus_acs::model::AcsGeoidQuery;
/// use bamcensus_core::model::identifier::{fips, GeoIdentifier, Geoid};
///
/// let data = r#"
/// [
///     ["NAME","B01001_001E","state","county","county subdivision"],
///     ["Campbellton CCD, Atascosa County, Texas","438","48","013","90595"]
/// ]"#;
/// let v: serde_json::Value = serde_json::from_str(data).unwrap();
/// let row = v.as_array().unwrap().get(1).unwrap();
/// let query = AcsGeoidQuery::CountySubdivision(
///     fips::State(48),
///     None,
///     None,
/// );
/// let deserialize_fn = query.build_deserialize_geoid_fn();
/// let get_cols = vec![String::from("NAME"),String::from("B01001_001E")];
/// let n_for_cols: usize = query.response_column_count();
/// let (geoid, acs_values) = deserialize(&row, &get_cols, n_for_cols, deserialize_fn.clone()).unwrap();
/// assert_eq!(geoid, GeoIdentifier::from(Geoid::CountySubdivision(fips::State(48), fips::County(13), fips::CountySubdivision(90595))))
///
/// ```
///
pub fn deserialize(
    row: &serde_json::Value,
    get_cols: &[String],
    n_for_cols: usize,
    deserialize_fn: DeserializeGeoidFn,
) -> Result<(GeoIdentifier, Vec<AcsValue>), AcsError> {
    let n_get_cols = get_cols.len();
    let values = row
        .as_array()
        .ok_or_else(|| AcsError::RowNotArray { row: row.clone() })?;
    let expected_len = n_get_cols + n_for_cols;
    if values.len() < expected_len {
        return Err(AcsError::RowTooShort {
            expected: expected_len,
            found: values.len(),
        });
    }

    // grab geoid from row
    let geoid_values = values[n_get_cols..].to_vec();
    let geoid = deserialize_fn(geoid_values)?;

    // grab all values from row
    let mut acs_values: Vec<AcsValue> = vec![];
    for idx in 0..n_get_cols {
        let name = &get_cols[idx];
        let value = values[idx].clone();
        let row = AcsValue {
            name: String::from(name),
            value,
        };
        acs_values.push(row);
    }
    Ok((geoid, acs_values))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AcsGeoidQuery, AcsType};
    use bamcensus_core::model::identifier::{fips, GeoIdentifierType};
    use bamcensus_core::ops::http::{ExponentialBackoff, RetryConfig};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpListener;

    fn test_query(base_url: String) -> Result<AcsApiQueryParams, AcsError> {
        let for_query = AcsGeoidQuery::new(None, Some(GeoIdentifierType::State))?;
        Ok(AcsApiQueryParams::new(
            Some(base_url),
            2022,
            AcsType::FiveYear,
            vec![String::from("NAME"), String::from("B01001_001E")],
            for_query,
            None,
        ))
    }

    async fn spawn_mock_server(
        response: &'static str,
        max_accepts: usize,
    ) -> Result<(String, Arc<AtomicUsize>, tokio::task::JoinHandle<()>), std::io::Error> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let url = format!("http://{}", listener.local_addr()?);
        let attempts = Arc::new(AtomicUsize::new(0));
        let server_attempts = attempts.clone();
        let handle = tokio::spawn(async move {
            for _ in 0..max_accepts {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                server_attempts.fetch_add(1, Ordering::SeqCst);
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
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });
        Ok((url, attempts, handle))
    }

    #[tokio::test]
    async fn interrupted_body_is_retried_and_returns_http_error(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (url, attempts, server) = spawn_mock_server(
            "HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\n[",
            2,
        )
        .await?;
        let client = RetryClient::new(RetryConfig::Custom {
            builder: ExponentialBackoff::builder()
                .retry_bounds(Duration::from_millis(1), Duration::from_millis(5)),
            max_retries: 1,
        });
        let query = test_query(url)?;

        let result = run_unvalidated(&client, &query).await;
        server.await?;

        assert_eq!(attempts.load(Ordering::SeqCst), 2);
        assert!(matches!(result, Err(AcsError::Http { .. })));
        Ok(())
    }

    #[tokio::test]
    async fn invalid_json_is_not_retried_and_returns_json_parse_error(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (url, attempts, server) = spawn_mock_server(
            "HTTP/1.1 200 OK\r\nContent-Length: 8\r\nConnection: close\r\n\r\nnot json",
            1,
        )
        .await?;
        let client = RetryClient::new(RetryConfig::Custom {
            builder: ExponentialBackoff::builder()
                .retry_bounds(Duration::from_millis(1), Duration::from_millis(5)),
            max_retries: 2,
        });
        let query = test_query(url)?;

        let result = run_unvalidated(&client, &query).await;
        server.await?;

        assert_eq!(attempts.load(Ordering::SeqCst), 1);
        assert!(matches!(result, Err(AcsError::JsonParse { .. })));
        Ok(())
    }

    #[tokio::test]
    async fn batch_run_validates_variables_and_fails_fast_before_data_requests(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use bamcensus_core::model::cache::{CacheConfig, CachePolicy};
        use tempfile::TempDir;

        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let base_url = format!("http://{}", listener.local_addr()?);
        let hits = Arc::new(AtomicUsize::new(0));
        let server_hits = hits.clone();
        let vars_body = r#"{"variables":{"NAME":{"label":"Geographic Area Name"},"B01001_001E":{"label":"Total"}}}"#;

        let server = tokio::spawn(async move {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            server_hits.fetch_add(1, Ordering::SeqCst);
            let mut reader = BufReader::new(&mut socket);
            let mut request_line = String::new();
            let _ = reader.read_line(&mut request_line).await;
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) if line == "\r\n" => break,
                    Ok(_) => {}
                }
            }
            assert!(request_line.contains("/variables.json"));
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                vars_body.len(),
                vars_body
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
        let for_query = AcsGeoidQuery::new(None, Some(GeoIdentifierType::State))?;
        let bad_query = AcsApiQueryParams::new(
            Some(base_url),
            2022,
            AcsType::FiveYear,
            vec![String::from("NAME"), String::from("B01001_BAD")],
            for_query,
            None,
        );

        let err = batch_run_with_cache(&client, &cache, &[bad_query])
            .await
            .unwrap_err();
        server.await?;

        assert!(matches!(err, AcsError::InvalidVariables { .. }));
        // Only /variables.json was fetched; no ACS data request was sent.
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        Ok(())
    }

    #[test]
    fn builds_and_deserializes_non_geoid_queries() -> Result<(), AcsError> {
        let ua_query = AcsGeoidQuery::new(None, Some(GeoIdentifierType::UrbanArea))?;
        assert_eq!(ua_query.to_query_key(), "&for=urban%20area:*");
        assert_eq!(ua_query.response_column_names(), vec!["urban area"]);

        let row = serde_json::json!(["Denver--Aurora, CO Urban Area", "2686147", "23527"]);
        let (id, vals) = deserialize(
            &row,
            &[String::from("NAME"), String::from("B01003_001E")],
            ua_query.response_column_count(),
            ua_query.build_deserialize_geoid_fn(),
        )?;
        assert_eq!(id, GeoIdentifier::UrbanArea(fips::UrbanArea(23527)));
        assert_eq!(vals.len(), 2);

        let exact_cbsa = AcsGeoidQuery::new(Some(GeoIdentifier::Cbsa(fips::Cbsa(19740))), None)?;
        assert_eq!(
            exact_cbsa.to_query_key(),
            "&for=metropolitan%20statistical%20area/micropolitan%20statistical%20area:19740"
        );

        let exact_cbsa_with_res = AcsGeoidQuery::new(
            Some(GeoIdentifier::Cbsa(fips::Cbsa(19740))),
            Some(GeoIdentifierType::Cbsa),
        )?;
        assert_eq!(exact_cbsa_with_res, exact_cbsa);

        let exact_ua_with_res = AcsGeoidQuery::new(
            Some(GeoIdentifier::UrbanArea(fips::UrbanArea(23527))),
            Some(GeoIdentifierType::UrbanArea),
        )?;
        assert_eq!(exact_ua_with_res.to_query_key(), "&for=urban%20area:23527");

        let csa_query = AcsGeoidQuery::new(None, Some(GeoIdentifierType::Csa))?;
        assert_eq!(
            csa_query.to_query_key(),
            "&for=combined%20statistical%20area:*"
        );

        let zcta_query = AcsGeoidQuery::new(None, Some(GeoIdentifierType::Zcta))?;
        assert_eq!(
            zcta_query.to_query_key(),
            "&for=zip%20code%20tabulation%20area:*"
        );
        Ok(())
    }
}
