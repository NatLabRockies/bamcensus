use crate::error::AcsError;
use crate::model::{AcsApiQueryParams, AcsValue, DeserializeGeoidFn};
use bamcensus_core::model::identifier::Geoid;
use bamcensus_core::ops::http::{RetryClient, TransientError};
use futures::{stream, StreamExt};
use itertools::Itertools;
use kdam::BarExt;
use reqwest::StatusCode;
use std::sync::{Arc, Mutex};

const MAX_CONCURRENT_REQUESTS: usize = 8;

/// sets up a run of ACS queries.
pub async fn batch_run(
    client: &RetryClient,
    queries: &[AcsApiQueryParams],
) -> Result<Vec<(Geoid, Vec<AcsValue>)>, AcsError> {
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
            let res = run(client, params).await;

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

/// sets up a run of an ACS query.
///
/// todo: this is faster than not parallel but we could probably do better if we
/// remove the awaits and let the coroutines do the work.
pub async fn run(
    client: &RetryClient,
    query: &AcsApiQueryParams,
) -> Result<Vec<(Geoid, Vec<AcsValue>)>, AcsError> {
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
                Ok(res) => res.json::<serde_json::Value>().await.map_err(|source| {
                    let is_decode = source.is_decode();
                    let err = AcsError::JsonParse {
                        url: url.clone(),
                        source,
                    };
                    if is_decode {
                        TransientError::Permanent(err)
                    } else {
                        TransientError::Transient(err)
                    }
                }),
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
/// use bamcensus_core::model::identifier::fips;
/// use bamcensus_core::model::identifier::Geoid;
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
/// assert_eq!(geoid, Geoid::CountySubdivision(fips::State(48), fips::County(13), fips::CountySubdivision(90595)))
///
/// ```
///
pub fn deserialize(
    row: &serde_json::Value,
    get_cols: &[String],
    n_for_cols: usize,
    deserialize_fn: DeserializeGeoidFn,
) -> Result<(Geoid, Vec<AcsValue>), AcsError> {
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
