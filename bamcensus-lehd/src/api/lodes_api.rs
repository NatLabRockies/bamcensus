use crate::error::LehdError;
use crate::model::{
    ChecksumPolicy, FallbackPolicy, LodesQuery, OdJobSegment, OdRecord, WacSegment, WacValue,
};
use crate::ops::{
    lodes_agg,
    lodes_download::{fetch_and_verify, validate_checksum_support},
    lodes_parse::{decode_area_csv, decode_od_csv, AreaKind},
};
use bamcensus_core::{
    model::identifier::{Geoid, GeoidType},
    ops::agg::NumericAggregation,
    ops::http::RetryClient,
};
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

async fn try_fetch_area_data(
    client: &RetryClient,
    url: &str,
    wac_segments: &[WacSegment],
    kind: AreaKind,
    checksum_policy: ChecksumPolicy,
) -> Result<Option<Vec<(Geoid, Vec<WacValue>)>>, LehdError> {
    fetch_and_verify(client, url, checksum_policy, |gzip_bytes, expected| {
        decode_area_csv(gzip_bytes, expected, url, wac_segments, kind)
    })
    .await
}

async fn try_fetch_od_data(
    client: &RetryClient,
    url: &str,
    od_segments: &[OdJobSegment],
    checksum_policy: ChecksumPolicy,
) -> Result<Option<Vec<OdRecord>>, LehdError> {
    fetch_and_verify(client, url, checksum_policy, |gzip_bytes, expected| {
        decode_od_csv(gzip_bytes, expected, url, od_segments)
    })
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

