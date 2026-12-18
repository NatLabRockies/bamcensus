use crate::error::LehdError;
use crate::model::{
    ChecksumPolicy, FallbackPolicy, LodesQuery, OdJobSegment, OdRecord, OdRow, OdValue, RacRow,
    WacRow, WacSegment, WacValue,
};
use crate::ops::lodes_agg;
use bamcensus_core::{
    model::identifier::{Geoid, GeoidType},
    ops::agg::NumericAggregation,
    ops::http::{RetryClient, TransientError},
};
use csv::ReaderBuilder;
use flate2::read::GzDecoder;
use futures::{stream, StreamExt};
use kdam::BarExt;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

const MAX_CONCURRENT_DOWNLOADS: usize = 8;

/// Downloaded WAC or RAC rows and the successful source year keyed by two-digit state FIPS.
/// States skipped after exhausting fallback candidates are omitted.
#[derive(Serialize, Deserialize)]
pub struct LodesWacResponse {
    pub rows: Vec<(Geoid, Vec<WacValue>)>,
    pub selected_years: BTreeMap<String, u64>,
}

/// Downloaded OD records and the successful source year keyed by two-digit workplace state FIPS.
/// States skipped after exhausting fallback candidates are omitted.
#[derive(Serialize, Deserialize)]
pub struct LodesOdResponse {
    pub rows: Vec<OdRecord>,
    pub selected_years: BTreeMap<String, u64>,
}

#[derive(Clone, Copy)]
enum AreaKind {
    Wac,
    Rac,
}

async fn fetch_gzip_bytes(client: &RetryClient, url: &str) -> Result<Option<Vec<u8>>, LehdError> {
    client
        .retry_transient(|| async move {
            let res = client.inner().get(url).send().await.map_err(|source| {
                TransientError::Transient(LehdError::HttpMiddleware {
                    url: url.to_string(),
                    source,
                })
            })?;

            let status = res.status();
            // Handle 404 as a recoverable error (state/year not available)
            if status == 404 {
                return Ok(None);
            }
            if status == 429 || status == 408 || status.is_server_error() {
                return Err(TransientError::Transient(LehdError::HttpStatus {
                    url: url.to_string(),
                    status: status.as_u16(),
                }));
            }
            if !status.is_success() {
                return Err(TransientError::Permanent(LehdError::HttpStatus {
                    url: url.to_string(),
                    status: status.as_u16(),
                }));
            }

            let bytes = res.bytes().await.map_err(|source| {
                TransientError::Transient(LehdError::Http {
                    url: url.to_string(),
                    source,
                })
            })?;
            Ok(Some(bytes.to_vec()))
        })
        .await
}

fn checksum_url(data_url: &str) -> Option<String> {
    data_url
        .strip_suffix(".csv.gz")
        .map(|stem| format!("{stem}.csv.sha256sum"))
}

fn parse_sha256sum(url: &str, body: &str) -> Result<[u8; 32], LehdError> {
    let hex_str = body
        .split_whitespace()
        .next()
        .ok_or_else(|| LehdError::InvalidChecksum {
            url: url.to_string(),
            reason: "empty checksum file".to_string(),
        })?;

    if hex_str.len() != 64 {
        return Err(LehdError::InvalidChecksum {
            url: url.to_string(),
            reason: format!("expected 64 hex characters, got {}", hex_str.len()),
        });
    }

    let mut digest = [0u8; 32];
    for (i, chunk) in hex_str.as_bytes().chunks_exact(2).enumerate() {
        let pair = std::str::from_utf8(chunk).map_err(|e| LehdError::InvalidChecksum {
            url: url.to_string(),
            reason: format!("non-UTF-8 checksum bytes: {e}"),
        })?;
        digest[i] = u8::from_str_radix(pair, 16).map_err(|e| LehdError::InvalidChecksum {
            url: url.to_string(),
            reason: format!("invalid hex digit in checksum: {e}"),
        })?;
    }
    Ok(digest)
}

async fn fetch_sha256_checksum(
    client: &RetryClient,
    url: &str,
) -> Result<Option<[u8; 32]>, LehdError> {
    client
        .retry_transient(|| async move {
            let res = client.inner().get(url).send().await.map_err(|source| {
                TransientError::Transient(LehdError::HttpMiddleware {
                    url: url.to_string(),
                    source,
                })
            })?;

            let status = res.status();
            if status == 404 {
                return Ok(None);
            }
            if status == 429 || status == 408 || status.is_server_error() {
                return Err(TransientError::Transient(LehdError::HttpStatus {
                    url: url.to_string(),
                    status: status.as_u16(),
                }));
            }
            if !status.is_success() {
                return Err(TransientError::Permanent(LehdError::HttpStatus {
                    url: url.to_string(),
                    status: status.as_u16(),
                }));
            }

            let text = res.text().await.map_err(|source| {
                TransientError::Transient(LehdError::Http {
                    url: url.to_string(),
                    source,
                })
            })?;
            parse_sha256sum(url, &text)
                .map(Some)
                .map_err(TransientError::Permanent)
        })
        .await
}

async fn fetch_gzip_and_checksum(
    client: &RetryClient,
    url: &str,
    checksum_policy: ChecksumPolicy,
) -> Result<Option<(Vec<u8>, Option<[u8; 32]>)>, LehdError> {
    let checksum_url_opt = checksum_url(url);
    let (gzip_res, checksum_res) = match checksum_url_opt.as_deref() {
        Some(c_url) => {
            let (g, c) = tokio::join!(
                fetch_gzip_bytes(client, url),
                fetch_sha256_checksum(client, c_url),
            );
            (g, Some(c))
        }
        None => (fetch_gzip_bytes(client, url).await, None),
    };

    let Some(gzip_bytes) = gzip_res? else {
        return Ok(None);
    };

    let expected_sha256 = match (checksum_res, checksum_url_opt) {
        (Some(res), Some(c_url)) => match res? {
            Some(digest) => Some(digest),
            None if checksum_policy.is_strict() => {
                return Err(LehdError::ChecksumMissing { url: c_url });
            }
            None => None,
        },
        _ => None,
    };

    Ok(Some((gzip_bytes, expected_sha256)))
}

/// Attempts to fetch and parse a single LODES WAC or RAC dataset from a URL.
async fn try_fetch_area_data(
    client: &RetryClient,
    url: &str,
    wac_segments: &[WacSegment],
    kind: AreaKind,
    checksum_policy: ChecksumPolicy,
) -> Result<Option<Vec<(Geoid, Vec<WacValue>)>>, LehdError> {
    let Some((gzip_bytes, _expected_sha256)) =
        fetch_gzip_and_checksum(client, url, checksum_policy).await?
    else {
        return Ok(None);
    };

    let mut reader = ReaderBuilder::new().from_reader(GzDecoder::new(&gzip_bytes[..]));
    let mut result = vec![];
    match kind {
        AreaKind::Wac => {
            for r in reader.deserialize() {
                let row: WacRow = r?;
                let geoid = row.geoid()?;
                let row_result = wac_segments
                    .iter()
                    .map(|segment| WacValue::new(*segment, row.get(segment)))
                    .collect();
                result.push((geoid, row_result));
            }
        }
        AreaKind::Rac => {
            for r in reader.deserialize() {
                let row: RacRow = r?;
                let geoid = row.geoid()?;
                let row_result = wac_segments
                    .iter()
                    .map(|segment| WacValue::new(*segment, row.get(segment)))
                    .collect();
                result.push((geoid, row_result));
            }
        }
    }

    Ok(Some(result))
}

async fn try_fetch_od_data(
    client: &RetryClient,
    url: &str,
    od_segments: &[OdJobSegment],
    checksum_policy: ChecksumPolicy,
) -> Result<Option<Vec<OdRecord>>, LehdError> {
    let Some((gzip_bytes, _expected_sha256)) =
        fetch_gzip_and_checksum(client, url, checksum_policy).await?
    else {
        return Ok(None);
    };

    let mut reader = ReaderBuilder::new().from_reader(GzDecoder::new(&gzip_bytes[..]));
    let mut result = vec![];
    for r in reader.deserialize() {
        let row: OdRow = r?;
        let origin = row.origin_geoid()?;
        let destination = row.destination_geoid()?;
        let values = od_segments
            .iter()
            .map(|segment| OdValue::new(*segment, row.get(segment)))
            .collect();
        result.push(OdRecord::new(origin, destination, values));
    }

    Ok(Some(result))
}

#[cfg(test)]
async fn try_fetch_lodes_data(
    client: &RetryClient,
    url: &str,
    wac_segments: &[WacSegment],
) -> Result<Option<Vec<(Geoid, Vec<WacValue>)>>, LehdError> {
    try_fetch_area_data(
        client,
        url,
        wac_segments,
        AreaKind::Wac,
        ChecksumPolicy::BestEffort,
    )
    .await
}

/// Applies the fallback policy to a structured LODES query.
async fn run_with_fallback<T, F, Fut>(
    query: &LodesQuery,
    fallback_policy: FallbackPolicy,
    fetch_fn: F,
) -> Result<Option<(u64, T)>, LehdError>
where
    F: Fn(String) -> Fut,
    Fut: std::future::Future<Output = Result<Option<T>, LehdError>>,
{
    let base_year = query.year();
    let candidate_years = fallback_policy.candidate_years(base_year);

    for year in candidate_years {
        let candidate_query = query.with_year(year);
        let url = match candidate_query.to_uri() {
            Ok(url) => url,
            Err(LehdError::UnavailableStateYear { .. }) => {
                // Statically known unavailable state/year combination, continue to next fallback candidate
                continue;
            }
            Err(e) => return Err(e),
        };
        match fetch_fn(url).await {
            Ok(Some(data)) => {
                if year != base_year {
                    eprintln!(
                        "LODES data for year {} not available; using {} instead",
                        base_year, year
                    );
                }
                return Ok(Some((year, data)));
            }
            Ok(None) => {
                // 404, continue to next fallback candidate
                continue;
            }
            Err(e) => {
                // Fatal error, don't retry
                return Err(e);
            }
        }
    }

    // All candidates exhausted without success
    Ok(None)
}

/// runs a set of LODES queries. each required LODES file is collected in
/// memory and deserialized into rows of Geoids with WacValues for each
/// requested WacSegment. the entire dataset is aggregated to the requested
/// output GeoidType, which should be
pub async fn run_wac(
    client: &RetryClient,
    queries: &[LodesQuery],
    wac_segments: &[WacSegment],
    agg: Option<(GeoidType, NumericAggregation)>,
) -> Result<Vec<(Geoid, Vec<WacValue>)>, LehdError> {
    run_wac_with_fallback(
        client,
        queries,
        wac_segments,
        agg,
        FallbackPolicy::FailAlways,
    )
    .await
}

/// runs a set of LODES queries with support for fallback policy when state/year is unavailable.
///
/// # Arguments
///
/// * `client` - HTTP client for making requests
/// * `queries` - List of structured LODES queries to fetch
/// * `wac_segments` - WAC segments to extract from each response
/// * `agg` - Optional aggregation specification
/// * `fallback_policy` - Policy for handling unavailable state/year combinations
pub async fn run_wac_with_fallback(
    client: &RetryClient,
    queries: &[LodesQuery],
    wac_segments: &[WacSegment],
    agg: Option<(GeoidType, NumericAggregation)>,
    fallback_policy: FallbackPolicy,
) -> Result<Vec<(Geoid, Vec<WacValue>)>, LehdError> {
    Ok(
        run_wac_queries(client, queries, wac_segments, agg, fallback_policy, false)
            .await?
            .rows,
    )
}

/// Run WAC queries while preserving the successful year for each state.
/// Aggregation changes the rows but does not change their source-year metadata.
/// Returns an error if queries select multiple source years for the same state.
pub async fn run_wac_with_fallback_and_metadata(
    client: &RetryClient,
    queries: &[LodesQuery],
    wac_segments: &[WacSegment],
    agg: Option<(GeoidType, NumericAggregation)>,
    fallback_policy: FallbackPolicy,
) -> Result<LodesWacResponse, LehdError> {
    run_wac_with_options(
        client,
        queries,
        wac_segments,
        agg,
        fallback_policy,
        ChecksumPolicy::BestEffort,
    )
    .await
}

/// Run WAC queries with explicit fallback and checksum verification policies while preserving
/// the successful year for each state.
pub async fn run_wac_with_options(
    client: &RetryClient,
    queries: &[LodesQuery],
    wac_segments: &[WacSegment],
    agg: Option<(GeoidType, NumericAggregation)>,
    fallback_policy: FallbackPolicy,
    checksum_policy: ChecksumPolicy,
) -> Result<LodesWacResponse, LehdError> {
    run_area_queries(
        client,
        queries,
        wac_segments,
        agg,
        fallback_policy,
        true,
        AreaKind::Wac,
        checksum_policy,
    )
    .await
}

/// Runs a set of LODES RAC queries with `FallbackPolicy::FailAlways`.
pub async fn run_rac(
    client: &RetryClient,
    queries: &[LodesQuery],
    rac_segments: &[WacSegment],
    agg: Option<(GeoidType, NumericAggregation)>,
) -> Result<Vec<(Geoid, Vec<WacValue>)>, LehdError> {
    run_rac_with_fallback(
        client,
        queries,
        rac_segments,
        agg,
        FallbackPolicy::FailAlways,
    )
    .await
}

/// Runs a set of LODES RAC queries with fallback policy support.
pub async fn run_rac_with_fallback(
    client: &RetryClient,
    queries: &[LodesQuery],
    rac_segments: &[WacSegment],
    agg: Option<(GeoidType, NumericAggregation)>,
    fallback_policy: FallbackPolicy,
) -> Result<Vec<(Geoid, Vec<WacValue>)>, LehdError> {
    Ok(run_area_queries(
        client,
        queries,
        rac_segments,
        agg,
        fallback_policy,
        false,
        AreaKind::Rac,
        ChecksumPolicy::BestEffort,
    )
    .await?
    .rows)
}

/// Runs RAC queries while preserving the successful source year for each state.
pub async fn run_rac_with_fallback_and_metadata(
    client: &RetryClient,
    queries: &[LodesQuery],
    rac_segments: &[WacSegment],
    agg: Option<(GeoidType, NumericAggregation)>,
    fallback_policy: FallbackPolicy,
) -> Result<LodesWacResponse, LehdError> {
    run_rac_with_options(
        client,
        queries,
        rac_segments,
        agg,
        fallback_policy,
        ChecksumPolicy::BestEffort,
    )
    .await
}

/// Run RAC queries with explicit fallback and checksum verification policies while preserving
/// the successful year for each state.
pub async fn run_rac_with_options(
    client: &RetryClient,
    queries: &[LodesQuery],
    rac_segments: &[WacSegment],
    agg: Option<(GeoidType, NumericAggregation)>,
    fallback_policy: FallbackPolicy,
    checksum_policy: ChecksumPolicy,
) -> Result<LodesWacResponse, LehdError> {
    run_area_queries(
        client,
        queries,
        rac_segments,
        agg,
        fallback_policy,
        true,
        AreaKind::Rac,
        checksum_policy,
    )
    .await
}

/// Runs a set of LODES OD queries with `FallbackPolicy::FailAlways`.
pub async fn run_od(
    client: &RetryClient,
    queries: &[LodesQuery],
    od_segments: &[OdJobSegment],
    agg: Option<(GeoidType, NumericAggregation)>,
) -> Result<Vec<OdRecord>, LehdError> {
    run_od_with_fallback(
        client,
        queries,
        od_segments,
        agg,
        FallbackPolicy::FailAlways,
    )
    .await
}

/// Runs a set of LODES OD queries with fallback policy support.
pub async fn run_od_with_fallback(
    client: &RetryClient,
    queries: &[LodesQuery],
    od_segments: &[OdJobSegment],
    agg: Option<(GeoidType, NumericAggregation)>,
    fallback_policy: FallbackPolicy,
) -> Result<Vec<OdRecord>, LehdError> {
    Ok(
        run_od_queries(
            client,
            queries,
            od_segments,
            agg,
            fallback_policy,
            false,
            ChecksumPolicy::BestEffort,
        )
        .await?
        .rows,
    )
}

/// Runs OD queries while preserving the successful source year for each workplace state.
pub async fn run_od_with_fallback_and_metadata(
    client: &RetryClient,
    queries: &[LodesQuery],
    od_segments: &[OdJobSegment],
    agg: Option<(GeoidType, NumericAggregation)>,
    fallback_policy: FallbackPolicy,
) -> Result<LodesOdResponse, LehdError> {
    run_od_with_options(
        client,
        queries,
        od_segments,
        agg,
        fallback_policy,
        ChecksumPolicy::BestEffort,
    )
    .await
}

/// Run OD queries with explicit fallback and checksum verification policies while preserving
/// the successful source year for each workplace state.
pub async fn run_od_with_options(
    client: &RetryClient,
    queries: &[LodesQuery],
    od_segments: &[OdJobSegment],
    agg: Option<(GeoidType, NumericAggregation)>,
    fallback_policy: FallbackPolicy,
    checksum_policy: ChecksumPolicy,
) -> Result<LodesOdResponse, LehdError> {
    run_od_queries(
        client,
        queries,
        od_segments,
        agg,
        fallback_policy,
        true,
        checksum_policy,
    )
    .await
}

fn validate_checksum_support(
    queries: &[LodesQuery],
    checksum_policy: ChecksumPolicy,
) -> Result<(), LehdError> {
    if checksum_policy.is_strict() {
        for query in queries {
            let edition = query.dataset.edition();
            if !edition.supports_checksums() {
                return Err(LehdError::UnsupportedChecksums { edition });
            }
        }
    }
    Ok(())
}

async fn run_wac_queries(
    client: &RetryClient,
    queries: &[LodesQuery],
    wac_segments: &[WacSegment],
    agg: Option<(GeoidType, NumericAggregation)>,
    fallback_policy: FallbackPolicy,
    preserve_years: bool,
) -> Result<LodesWacResponse, LehdError> {
    run_area_queries(
        client,
        queries,
        wac_segments,
        agg,
        fallback_policy,
        preserve_years,
        AreaKind::Wac,
        ChecksumPolicy::BestEffort,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn run_area_queries(
    client: &RetryClient,
    queries: &[LodesQuery],
    wac_segments: &[WacSegment],
    agg: Option<(GeoidType, NumericAggregation)>,
    fallback_policy: FallbackPolicy,
    preserve_years: bool,
    kind: AreaKind,
    checksum_policy: ChecksumPolicy,
) -> Result<LodesWacResponse, LehdError> {
    validate_checksum_support(queries, checksum_policy)?;
    // setup progress bar
    let pb_builder = kdam::BarBuilder::default()
        .total(queries.len())
        .desc("LODES downloads");
    let pb = Arc::new(Mutex::new(
        pb_builder.build().map_err(LehdError::ProgressBar)?,
    ));

    // run each query in parallel with bounded concurrency and fallback logic
    let responses = queries.iter().map(|query| {
        let client = &client;
        let wac_segments = &wac_segments;
        let pb = pb.clone();
        async move {
            let result = run_with_fallback(query, fallback_policy, |url| async move {
                try_fetch_area_data(client, &url, wac_segments, kind, checksum_policy).await
            })
            .await;

            // update progress bar
            let _pb_update_result = pb
                .lock()
                .map_err(|e| {
                    LehdError::ProgressBar(format!("failure aquiring progress bar mutex lock: {e}"))
                })
                .and_then(|mut pb_guard| {
                    pb_guard
                        .update(1)
                        .map_err(|e| LehdError::ProgressBar(format!("failure on pb update: {e}")))
                })?;

            match result? {
                Some((year, data)) => Ok((Some((query.state_code.to_fips_string(), year)), data)),
                None if fallback_policy == FallbackPolicy::FailAlways => {
                    Err(LehdError::DataUnavailable {
                        query: query.to_string(),
                    })
                }
                None => {
                    eprintln!("LODES data not available for {query} after exhausting fallback years; skipping");
                    Ok((None, Vec::new()))
                }
            }
        }
    });

    // join query result
    let responses = stream::iter(responses)
        .buffer_unordered(MAX_CONCURRENT_DOWNLOADS)
        .collect::<Vec<_>>()
        .await
        .into_iter()
        .collect::<Result<Vec<_>, LehdError>>()?;
    let mut selected_years = BTreeMap::new();
    let mut response_rows = Vec::new();
    for (selected_year, rows) in responses {
        if preserve_years {
            if let Some((state, year)) = selected_year {
                if let Some(previous) = selected_years.insert(state.clone(), year) {
                    if previous != year {
                        return Err(LehdError::ConflictingSourceYears {
                            state,
                            previous,
                            current: year,
                        });
                    }
                }
            }
        }
        response_rows.extend(rows);
    }
    eprintln!(); // progress bar terminated

    // if requested, aggregate the result
    let aggregated_rows = match agg {
        Some((output_geoid_type, agg)) => {
            lodes_agg::aggregate_lodes_wac(&response_rows, output_geoid_type, agg)?
        }
        None => response_rows.to_vec(),
    };
    Ok(LodesWacResponse {
        rows: aggregated_rows,
        selected_years,
    })
}

async fn run_od_queries(
    client: &RetryClient,
    queries: &[LodesQuery],
    od_segments: &[OdJobSegment],
    agg: Option<(GeoidType, NumericAggregation)>,
    fallback_policy: FallbackPolicy,
    preserve_years: bool,
    checksum_policy: ChecksumPolicy,
) -> Result<LodesOdResponse, LehdError> {
    validate_checksum_support(queries, checksum_policy)?;
    let pb_builder = kdam::BarBuilder::default()
        .total(queries.len())
        .desc("LODES OD downloads");
    let pb = Arc::new(Mutex::new(
        pb_builder.build().map_err(LehdError::ProgressBar)?,
    ));

    let responses = queries.iter().map(|query| {
        let client = &client;
        let od_segments = &od_segments;
        let pb = pb.clone();
        async move {
            let result = run_with_fallback(query, fallback_policy, |url| async move {
                try_fetch_od_data(client, &url, od_segments, checksum_policy).await
            })
            .await;

            let _pb_update_result = pb
                .lock()
                .map_err(|e| {
                    LehdError::ProgressBar(format!("failure aquiring progress bar mutex lock: {e}"))
                })
                .and_then(|mut pb_guard| {
                    pb_guard
                        .update(1)
                        .map_err(|e| LehdError::ProgressBar(format!("failure on pb update: {e}")))
                })?;

            match result? {
                Some((year, data)) => Ok((Some((query.state_code.to_fips_string(), year)), data)),
                None if fallback_policy == FallbackPolicy::FailAlways => {
                    Err(LehdError::DataUnavailable {
                        query: query.to_string(),
                    })
                }
                None => {
                    eprintln!("LODES data not available for {query} after exhausting fallback years; skipping");
                    Ok((None, Vec::new()))
                }
            }
        }
    });

    let responses = stream::iter(responses)
        .buffer_unordered(MAX_CONCURRENT_DOWNLOADS)
        .collect::<Vec<_>>()
        .await
        .into_iter()
        .collect::<Result<Vec<_>, LehdError>>()?;
    let mut selected_years = BTreeMap::new();
    let mut response_rows = Vec::new();
    for (selected_year, rows) in responses {
        if preserve_years {
            if let Some((state, year)) = selected_year {
                if let Some(previous) = selected_years.insert(state.clone(), year) {
                    if previous != year {
                        return Err(LehdError::ConflictingSourceYears {
                            state,
                            previous,
                            current: year,
                        });
                    }
                }
            }
        }
        response_rows.extend(rows);
    }
    eprintln!();

    let aggregated_rows = match agg {
        Some((output_geoid_type, agg)) => {
            lodes_agg::aggregate_lodes_od(&response_rows, output_geoid_type, agg)?
        }
        None => response_rows,
    };
    Ok(LodesOdResponse {
        rows: aggregated_rows,
        selected_years,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::LodesDataset;
    use clap::ValueEnum;
    use flate2::{write::GzEncoder, Compression};
    use reqwest_middleware::{ClientBuilder, RequestBuilder};
    use std::io::Write;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    fn gzip_rows(state: &str) -> Vec<u8> {
        let segments = WacSegment::value_variants();
        let mut writer = csv::Writer::from_writer(Vec::new());
        let mut header = vec!["w_geocode".to_string()];
        header.extend(segments.iter().map(ToString::to_string));
        header.push("createdate".to_string());
        writer.write_record(header).unwrap();
        if state != "46" {
            for block in ["001", "002"] {
                let mut row = vec![format!("{state}0010001001{block}")];
                row.extend(segments.iter().map(|_| "10".to_string()));
                row.push("20200101".to_string());
                writer.write_record(row).unwrap();
            }
        }
        let mut gzip = GzEncoder::new(Vec::new(), Compression::default());
        gzip.write_all(&writer.into_inner().unwrap()).unwrap();
        gzip.finish().unwrap()
    }

    async fn mock_client() -> (RetryClient, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let client = ClientBuilder::new(reqwest_middleware::reqwest::Client::new())
            .with_init(move |request: RequestBuilder| {
                let (client, request) = request.build_split();
                let mut request = request.unwrap();
                *request.url_mut() = format!("{base}{}", request.url().path()).parse().unwrap();
                RequestBuilder::from_parts(client, request)
            })
            .build()
            .into();
        let server = tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut reader = BufReader::new(&mut socket);
                let mut request = String::new();
                reader.read_line(&mut request).await.unwrap();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).await.unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                }
                let (status, body) = if request.contains("co_wac_S000_JT00_2020")
                    || request.contains("co_wac_S000_JT00_2021")
                {
                    (200, gzip_rows("08"))
                } else if request.contains("ca_wac_S000_JT00_2019") {
                    (200, gzip_rows("06"))
                } else if request.contains("ak_wac_S000_JT00_2016") {
                    (200, gzip_rows("02"))
                } else if request.contains("sd_wac_S000_JT00_2020") {
                    (200, gzip_rows("46"))
                } else if request.contains("ri_wac_S000_JT00_2021") {
                    (503, Vec::new())
                } else if request.contains("nv_wac_S000_JT00_2020") {
                    let mut gzip = GzEncoder::new(Vec::new(), Compression::default());
                    gzip.write_all(b"w_geocode,C000\n080010001001001,invalid\n")
                        .unwrap();
                    (200, gzip.finish().unwrap())
                } else {
                    (404, Vec::new())
                };
                let headers = format!(
                    "HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                socket.write_all(headers.as_bytes()).await.unwrap();
                socket.write_all(&body).await.unwrap();
            }
        });
        (client, server)
    }

    fn query(state: &str, year: u64) -> LodesQuery {
        LodesDataset::default()
            .with_year(year)
            .create_query(&Geoid::try_from(state).unwrap())
            .unwrap()
    }

    #[tokio::test]
    async fn selected_years_survive_fallback_and_aggregation_and_omit_skipped_states() {
        let (client, server) = mock_client().await;
        let queries = ["08", "06", "02", "44", "46"].map(|state| query(state, 2020));
        let result = run_wac_with_fallback_and_metadata(
            &client,
            &queries,
            &[WacSegment::C000],
            Some((GeoidType::County, NumericAggregation::Sum)),
            FallbackPolicy::TryPreviousYears(4),
        )
        .await
        .unwrap();
        assert_eq!(
            result.selected_years,
            BTreeMap::from([
                ("02".to_string(), 2016),
                ("06".to_string(), 2019),
                ("08".to_string(), 2020),
                ("46".to_string(), 2020),
            ])
        );
        assert_eq!(result.rows.len(), 3);
        assert!(result
            .rows
            .iter()
            .all(|(_, values)| values[0].value == 20.0));
        server.abort();
    }

    #[tokio::test]
    async fn selected_years_support_forward_fallback_and_rows_only_api() {
        let (client, server) = mock_client().await;
        let result = run_wac_with_fallback_and_metadata(
            &client,
            &[query("08", 2019)],
            &[WacSegment::C000],
            None,
            FallbackPolicy::TryNextYears(1),
        )
        .await
        .unwrap();
        assert_eq!(result.selected_years["08"], 2020);
        assert_eq!(result.rows.len(), 2);
        let rows = run_wac(&client, &[query("08", 2020)], &[WacSegment::C000], None)
            .await
            .unwrap();
        assert_eq!(rows.len(), 2);
        let error = run_wac(&client, &[query("08", 2019)], &[WacSegment::C000], None)
            .await
            .err()
            .unwrap();
        assert!(error.to_string().contains("not available"));
        server.abort();
    }

    #[tokio::test]
    async fn metadata_does_not_hide_http_or_parse_errors() {
        let (client, server) = mock_client().await;
        for (state, year, message) in [("44", 2021, "503"), ("32", 2020, "failure reading")] {
            let error = run_wac_with_fallback_and_metadata(
                &client,
                &[query(state, year)],
                &[WacSegment::C000],
                None,
                FallbackPolicy::TryPreviousYears(2),
            )
            .await
            .err()
            .unwrap();
            assert!(error.to_string().contains(message), "{error}");
        }
        server.abort();
    }

    #[tokio::test]
    async fn conflicting_state_years_are_rejected_only_by_metadata_api() {
        let (client, server) = mock_client().await;
        let queries = [query("06", 2019), query("06", 2020)];
        let result = run_wac_with_fallback_and_metadata(
            &client,
            &queries,
            &[WacSegment::C000],
            None,
            FallbackPolicy::TryPreviousYears(1),
        )
        .await
        .unwrap();
        assert_eq!(result.selected_years["06"], 2019);
        assert_eq!(result.rows.len(), 4);

        let queries = [query("08", 2020), query("08", 2021)];
        let error = run_wac_with_fallback_and_metadata(
            &client,
            &queries,
            &[WacSegment::C000],
            None,
            FallbackPolicy::FailAlways,
        )
        .await
        .err()
        .unwrap();
        assert!(error.to_string().contains("multiple LODES source years"));
        let rows = run_wac(&client, &queries, &[WacSegment::C000], None)
            .await
            .unwrap();
        assert_eq!(rows.len(), 4);
        server.abort();
    }

    #[tokio::test]
    async fn persistent_503_respects_retry_budget() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Duration;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!(
            "http://{}/ri_wac_S000_JT00_2021.csv.gz",
            listener.local_addr().unwrap()
        );
        let attempts = Arc::new(AtomicUsize::new(0));
        let server_attempts = attempts.clone();

        let server = tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                server_attempts.fetch_add(1, Ordering::SeqCst);
                let mut reader = BufReader::new(&mut socket);
                let mut line = String::new();
                loop {
                    line.clear();
                    if reader.read_line(&mut line).await.unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                }
                socket
                    .write_all(
                        b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    )
                    .await
                    .unwrap();
            }
        });

        let client = RetryClient::builder()
            .with_retry_bounds(Duration::from_millis(1), Duration::from_millis(10))
            .with_max_retries(1)
            .build();
        let err = try_fetch_lodes_data(&client, &url, &[WacSegment::C000])
            .await
            .unwrap_err();
        assert!(err.to_string().contains("503"), "{err}");
        assert_eq!(attempts.load(Ordering::SeqCst), 2);
        server.abort();
    }

    fn gzip_rac_rows(state: &str) -> Vec<u8> {
        let segments = WacSegment::value_variants();
        let mut writer = csv::Writer::from_writer(Vec::new());
        let mut header = vec!["h_geocode".to_string()];
        header.extend(segments.iter().map(ToString::to_string));
        header.push("createdate".to_string());
        writer.write_record(header).unwrap();
        for block in ["001", "002"] {
            let mut row = vec![format!("{state}0010001001{block}")];
            row.extend(segments.iter().map(|_| "15".to_string()));
            row.push("20200101".to_string());
            writer.write_record(row).unwrap();
        }
        let mut gzip = GzEncoder::new(Vec::new(), Compression::default());
        gzip.write_all(&writer.into_inner().unwrap()).unwrap();
        gzip.finish().unwrap()
    }

    fn gzip_od_rows() -> Vec<u8> {
        let segments = OdJobSegment::value_variants();
        let mut writer = csv::Writer::from_writer(Vec::new());
        let mut header = vec!["w_geocode".to_string(), "h_geocode".to_string()];
        header.extend(segments.iter().map(ToString::to_string));
        header.push("createdate".to_string());
        writer.write_record(header).unwrap();
        for (w, h, val) in [
            ("080310001001001", "080590001001001", "5"),
            ("080310001001002", "080590001001002", "7"),
        ] {
            let mut row = vec![w.to_string(), h.to_string()];
            row.extend(segments.iter().map(|_| val.to_string()));
            row.push("20200101".to_string());
            writer.write_record(row).unwrap();
        }
        let mut gzip = GzEncoder::new(Vec::new(), Compression::default());
        gzip.write_all(&writer.into_inner().unwrap()).unwrap();
        gzip.finish().unwrap()
    }

    #[tokio::test]
    async fn rac_and_od_reject_non_lodes8_and_download_and_aggregate_lodes8() {
        use crate::model::{LodesEdition, LodesJobType, OdPart, WorkplaceSegment};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let client: RetryClient = ClientBuilder::new(reqwest_middleware::reqwest::Client::new())
            .with_init(move |request: RequestBuilder| {
                let (client, request) = request.build_split();
                let mut request = request.unwrap();
                *request.url_mut() = format!("{base}{}", request.url().path()).parse().unwrap();
                RequestBuilder::from_parts(client, request)
            })
            .build()
            .into();
        let server = tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut reader = BufReader::new(&mut socket);
                let mut request = String::new();
                reader.read_line(&mut request).await.unwrap();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).await.unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                }
                let (status, body) = if request.contains("co_rac_S000_JT00_2020") {
                    (200, gzip_rac_rows("08"))
                } else if request.contains("co_od_main_JT00_2020") {
                    (200, gzip_od_rows())
                } else {
                    (404, Vec::new())
                };
                let headers = format!(
                    "HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                socket.write_all(headers.as_bytes()).await.unwrap();
                socket.write_all(&body).await.unwrap();
            }
        });

        let co = Geoid::try_from("08").unwrap();
        let lodes7_rac = LodesDataset::RAC {
            edition: LodesEdition::Lodes7,
            job_type: LodesJobType::JT00,
            segment: WorkplaceSegment::S000,
            year: 2020,
        }
        .create_query(&co)
        .unwrap();
        let err = run_rac(&client, &[lodes7_rac], &[WacSegment::C000], None)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("LODES8 only"), "{err}");

        let lodes7_od = LodesDataset::OD {
            edition: LodesEdition::Lodes7,
            job_type: LodesJobType::JT00,
            od_part: OdPart::Main,
            year: 2020,
        }
        .create_query(&co)
        .unwrap();
        let err = run_od(&client, &[lodes7_od], &[OdJobSegment::S000], None)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("LODES8 only"), "{err}");

        let rac_query = LodesDataset::RAC {
            edition: LodesEdition::Lodes8,
            job_type: LodesJobType::JT00,
            segment: WorkplaceSegment::S000,
            year: 2021,
        }
        .create_query(&co)
        .unwrap();
        let rac_res = run_rac_with_fallback_and_metadata(
            &client,
            &[rac_query],
            &[WacSegment::C000],
            Some((GeoidType::County, NumericAggregation::Sum)),
            FallbackPolicy::TryPreviousYears(1),
        )
        .await
        .unwrap();
        assert_eq!(rac_res.selected_years["08"], 2020);
        assert_eq!(rac_res.rows.len(), 1);
        assert_eq!(rac_res.rows[0].1[0].value, 30.0);

        let od_query = LodesDataset::OD {
            edition: LodesEdition::Lodes8,
            job_type: LodesJobType::JT00,
            od_part: OdPart::Main,
            year: 2020,
        }
        .create_query(&co)
        .unwrap();
        let od_res = run_od_with_fallback_and_metadata(
            &client,
            &[od_query],
            &[OdJobSegment::S000],
            Some((GeoidType::County, NumericAggregation::Sum)),
            FallbackPolicy::FailAlways,
        )
        .await
        .unwrap();
        assert_eq!(od_res.selected_years["08"], 2020);
        assert_eq!(od_res.rows.len(), 1);
        assert_eq!(od_res.rows[0].origin, Geoid::try_from("08059").unwrap());
        assert_eq!(
            od_res.rows[0].destination,
            Geoid::try_from("08031").unwrap()
        );
        assert_eq!(od_res.rows[0].values[0].value, 12.0);
        server.abort();
    }
}
