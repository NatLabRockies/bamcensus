#![allow(clippy::unwrap_used)]

use bamcensus_core::{
    model::identifier::{Geoid, GeoidType},
    ops::agg::NumericAggregation,
    ops::http::RetryClient,
};
use bamcensus_lehd::api::lodes_api::{
    run_od, run_od_with_fallback_and_metadata, run_rac, run_rac_with_fallback_and_metadata,
    run_wac, run_wac_with_fallback_and_metadata, run_wac_with_options,
};
use bamcensus_lehd::model::{
    ChecksumPolicy, FallbackPolicy, LodesDataset, LodesEdition, LodesJobType, LodesQuery,
    OdJobSegment, OdPart, WacSegment, WorkplaceSegment,
};
use bamcensus_lehd::ops::lodes_download::{fetch_and_verify, format_sha256_hex};
use bamcensus_lehd::ops::lodes_parse::{decode_area_csv, AreaKind};
use bamcensus_lehd::LehdError;
use clap::ValueEnum;
use flate2::{write::GzEncoder, Compression};
use reqwest_middleware::{ClientBuilder, RequestBuilder};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

fn gzip_with_sha256(csv_bytes: &[u8], filename: &str) -> (Vec<u8>, Vec<u8>) {
    let digest: [u8; 32] = Sha256::digest(csv_bytes).into();
    let sum_body = format!("{}  {filename}\n", format_sha256_hex(&digest)).into_bytes();
    let mut gzip = GzEncoder::new(Vec::new(), Compression::default());
    gzip.write_all(csv_bytes).unwrap();
    (gzip.finish().unwrap(), sum_body)
}

fn wac_csv_bytes(state: &str) -> Vec<u8> {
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
    writer.into_inner().unwrap()
}

fn rac_csv_bytes(state: &str) -> Vec<u8> {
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
    writer.into_inner().unwrap()
}

fn od_csv_bytes() -> Vec<u8> {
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
    writer.into_inner().unwrap()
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
            let (status, body) = if request.contains("co_wac_S000_JT00_2020.csv.gz")
                || request.contains("co_wac_S000_JT00_2021.csv.gz")
            {
                (200, gzip_with_sha256(&wac_csv_bytes("08"), "co_wac.csv").0)
            } else if request.contains("co_wac_S000_JT00_2020.csv.sha256sum")
                || request.contains("co_wac_S000_JT00_2021.csv.sha256sum")
            {
                (200, gzip_with_sha256(&wac_csv_bytes("08"), "co_wac.csv").1)
            } else if request.contains("ca_wac_S000_JT00_2019.csv.gz") {
                (200, gzip_with_sha256(&wac_csv_bytes("06"), "ca_wac.csv").0)
            } else if request.contains("ca_wac_S000_JT00_2019.csv.sha256sum") {
                (200, gzip_with_sha256(&wac_csv_bytes("06"), "ca_wac.csv").1)
            } else if request.contains("ak_wac_S000_JT00_2016.csv.gz") {
                (200, gzip_with_sha256(&wac_csv_bytes("02"), "ak_wac.csv").0)
            } else if request.contains("ak_wac_S000_JT00_2016.csv.sha256sum") {
                (200, gzip_with_sha256(&wac_csv_bytes("02"), "ak_wac.csv").1)
            } else if request.contains("sd_wac_S000_JT00_2020.csv.gz") {
                (200, gzip_with_sha256(&wac_csv_bytes("46"), "sd_wac.csv").0)
            } else if request.contains("sd_wac_S000_JT00_2020.csv.sha256sum") {
                (404, Vec::new())
            } else if request.contains("ri_wac_S000_JT00_2021") {
                (503, Vec::new())
            } else if request.contains("nv_wac_S000_JT00_2020.csv.gz") {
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
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "http://{}/ri_wac_S000_JT00_2021.csv.gz",
        listener.local_addr().unwrap()
    );
    let data_attempts = Arc::new(AtomicUsize::new(0));
    let server_data_attempts = data_attempts.clone();

    let server = tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(&mut socket);
            let mut request = String::new();
            reader.read_line(&mut request).await.unwrap();
            if request.contains(".csv.gz") {
                server_data_attempts.fetch_add(1, Ordering::SeqCst);
            }
            loop {
                let mut line = String::new();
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

    let err = fetch_and_verify(&client, &url, ChecksumPolicy::BestEffort, |bytes, sha| {
        decode_area_csv(bytes, sha, &url, &[WacSegment::C000], AreaKind::Wac)
    })
    .await
    .unwrap_err();
    assert!(err.to_string().contains("503"), "{err}");
    assert_eq!(data_attempts.load(Ordering::SeqCst), 2);
    server.abort();
}

#[tokio::test]
async fn rac_and_od_reject_non_lodes8_and_download_and_aggregate_lodes8() {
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
            let (status, body) = if request.contains("co_rac_S000_JT00_2020.csv.gz") {
                (200, gzip_with_sha256(&rac_csv_bytes("08"), "co_rac.csv").0)
            } else if request.contains("co_rac_S000_JT00_2020.csv.sha256sum") {
                (200, gzip_with_sha256(&rac_csv_bytes("08"), "co_rac.csv").1)
            } else if request.contains("co_od_main_JT00_2020.csv.gz") {
                (200, gzip_with_sha256(&od_csv_bytes(), "co_od.csv").0)
            } else if request.contains("co_od_main_JT00_2020.csv.sha256sum") {
                (200, gzip_with_sha256(&od_csv_bytes(), "co_od.csv").1)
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

#[tokio::test]
async fn strict_checksum_policy_requires_sha256_and_rejects_lodes7() {
    let (client, server) = mock_client().await;

    let sd_query = query("46", 2020);
    run_wac_with_options(
        &client,
        &[sd_query],
        &[WacSegment::C000],
        None,
        FallbackPolicy::FailAlways,
        ChecksumPolicy::BestEffort,
    )
    .await
    .unwrap();

    let err = run_wac_with_options(
        &client,
        &[sd_query],
        &[WacSegment::C000],
        None,
        FallbackPolicy::FailAlways,
        ChecksumPolicy::Strict,
    )
    .await
    .err()
    .unwrap();
    assert!(matches!(err, LehdError::ChecksumMissing { .. }), "{err}");

    let lodes7_query = LodesDataset::WAC {
        edition: LodesEdition::Lodes7,
        job_type: LodesJobType::JT00,
        segment: WorkplaceSegment::S000,
        year: 2016,
    }
    .create_query(&Geoid::try_from("08").unwrap())
    .unwrap();
    let err = run_wac_with_options(
        &client,
        &[lodes7_query],
        &[WacSegment::C000],
        None,
        FallbackPolicy::FailAlways,
        ChecksumPolicy::Strict,
    )
    .await
    .err()
    .unwrap();
    assert!(
        matches!(
            err,
            LehdError::UnsupportedChecksums {
                edition: LodesEdition::Lodes7
            }
        ),
        "{err}"
    );
    server.abort();
}

#[tokio::test]
async fn checksum_mismatch_retries_transiently_and_fails_when_persistent() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "http://{}/co_wac_S000_JT00_2020.csv.gz",
        listener.local_addr().unwrap()
    );
    let data_attempts = Arc::new(AtomicUsize::new(0));
    let server_data_attempts = data_attempts.clone();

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
            let (status, body) = if request.contains(".csv.gz") {
                server_data_attempts.fetch_add(1, Ordering::SeqCst);
                (200, gzip_with_sha256(&wac_csv_bytes("08"), "co_wac.csv").0)
            } else if request.contains(".csv.sha256sum") {
                let wrong_sum = format!("{}  co_wac.csv\n", "0".repeat(64)).into_bytes();
                (200, wrong_sum)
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

    let client = RetryClient::builder()
        .with_retry_bounds(Duration::from_millis(1), Duration::from_millis(10))
        .with_max_retries(1)
        .build();

    let err = fetch_and_verify(&client, &url, ChecksumPolicy::Strict, |bytes, sha| {
        decode_area_csv(bytes, sha, &url, &[WacSegment::C000], AreaKind::Wac)
    })
    .await
    .unwrap_err();
    assert!(matches!(err, LehdError::ChecksumMismatch { .. }), "{err}");
    assert_eq!(data_attempts.load(Ordering::SeqCst), 2);
    server.abort();
}
