use crate::error::TigerError;
use crate::model::TigerResource;
use crate::model::TigerResourceBuilder;
use bamcensus_core::model::identifier::Geoid;
use bamcensus_core::model::identifier::GeoidType;
use bamcensus_core::ops::http::{RetryClient, TransientError};
use futures::{stream, StreamExt};
use geo_types::Geometry;
use itertools::Itertools;
use kdam::BarExt;
use log;
use reqwest::StatusCode;
use shapefile::dbase::Record;
use shapefile::{dbase, Shape, ShapeReader};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::io::AsyncWriteExt;
use zip::ZipArchive;

const MAX_CONCURRENT_DOWNLOADS: usize = 8;

/// runs as many downloads of TIGER/Lines files as needed to cover
/// the target geoids. return only rows matching the requested geoids.
///
/// this requires downloading .zip archives from the TIGER/Lines HTTP
/// site. the archives are Shapefile archives, and there isn't great
/// tooling to stream these data sources, so here we chose to download
/// the archives, unpack, and then load from the extracted file paths.
pub async fn run(
    client: &RetryClient,
    builder: &TigerResourceBuilder,
    geoids: &[&Geoid],
) -> Result<Vec<Result<Vec<(Geoid, Geometry)>, TigerError>>, TigerError> {
    let uris = builder.create_resources(geoids)?;
    let lookup = geoids.iter().collect::<HashSet<_>>();

    let pb_builder = kdam::BarBuilder::default()
        .total(uris.len())
        .desc("TIGER/Lines downloads");
    let pb = Arc::new(Mutex::new(
        pb_builder.build().map_err(TigerError::ProgressBar)?,
    ));

    let run_results = uris.into_iter().map(|tiger| {
        log::debug!("downloading {}", tiger.uri);
        let client = &client;
        let lookup = &lookup;
        let pb = pb.clone();
        async move {
            let result = read_resource(client, &tiger, |shape, record| {
                into_geoid_and_geometry(shape, record, lookup, &tiger)
            })
            .await?;

            // update progress bar
            let mut pb_update = pb.lock().map_err(|e| {
                TigerError::ProgressBar(format!("failure acquiring progress bar mutex lock: {e}"))
            })?;
            pb_update
                .update(1)
                .map_err(|e| TigerError::ProgressBar(format!("failure on pb update: {e}")))?;
            pb_update.set_description(tiger.uri.split('/').next_back().unwrap_or_default());

            Ok(result)
        }
    });
    let result = stream::iter(run_results)
        .buffer_unordered(MAX_CONCURRENT_DOWNLOADS)
        .collect::<Vec<_>>()
        .await;
    eprintln!(); // terminate progress bar
    Ok(result)
}

pub(crate) async fn read_resource<T>(
    client: &RetryClient,
    resource: &TigerResource,
    select: impl Fn(Shape, Record) -> Result<Option<T>, TigerError>,
) -> Result<Vec<T>, TigerError> {
    let file = get_or_download_tiger_zip(client, &resource.uri).await?;
    let mut archive = ZipArchive::new(file).map_err(|source| TigerError::Zip {
        context: format!("failure reading TIGER archive {}", resource.uri),
        source,
    })?;
    let shp_filename = get_zip_filename(&archive, ".shp")?;
    let dbf_filename = get_zip_filename(&archive, ".dbf")?;
    let shp_contents = zip_file_into_string(&mut archive, &shp_filename)?;
    let dbf_contents = zip_file_into_string(&mut archive, &dbf_filename)?;
    let mut reader = create_shapefile_reader(&shp_contents, &dbf_contents)?;
    let mut result = Vec::new();
    for row in reader.iter_shapes_and_records() {
        let (shape, record) = row.map_err(|source| TigerError::Shapefile {
            context: "failure reading shapefile shape/record".to_string(),
            source,
        })?;
        if let Some(selected) = select(shape, record)? {
            result.push(selected);
        }
    }
    Ok(result)
}

async fn get_or_download_tiger_zip(client: &RetryClient, uri: &str) -> Result<File, TigerError> {
    if let Some(cache_path) = tiger_cache_path(uri) {
        return get_or_download_cached(client, uri, &cache_path).await;
    }

    let file = tempfile::tempfile().map_err(|source| TigerError::Io {
        context: "failure creating temporary zip archive file".to_string(),
        source,
    })?;
    download(
        client,
        uri,
        file.try_clone().map_err(|source| TigerError::Io {
            context: "failure cloning temporary TIGER archive".to_string(),
            source,
        })?,
    )
    .await?;
    use std::io::Seek;
    let mut file = file;
    file.rewind().map_err(|source| TigerError::Io {
        context: "failure rewinding temporary TIGER archive".to_string(),
        source,
    })?;
    Ok(file)
}

async fn get_or_download_cached(
    client: &RetryClient,
    uri: &str,
    cache_path: &std::path::Path,
) -> Result<File, TigerError> {
    if cache_path.exists() {
        log::debug!("using cached TIGER archive {}", cache_path.display());
        return File::open(cache_path).map_err(|source| TigerError::Io {
            context: format!(
                "failure opening cached TIGER archive {}",
                cache_path.display()
            ),
            source,
        });
    }
    let parent = cache_path
        .parent()
        .ok_or_else(|| TigerError::InvalidCachePath {
            path: cache_path.display().to_string(),
        })?;
    fs::create_dir_all(parent).map_err(|source| TigerError::Io {
        context: format!(
            "failure creating TIGER cache directory {}",
            parent.display()
        ),
        source,
    })?;
    let temp = tempfile::Builder::new()
        .prefix(".tiger-")
        .suffix(".zip.part")
        .tempfile_in(parent)
        .map_err(|source| TigerError::Io {
            context: "failure creating temporary TIGER archive".to_string(),
            source,
        })?;
    let write_file = temp.reopen().map_err(|source| TigerError::Io {
        context: "failure opening temporary TIGER archive".to_string(),
        source,
    })?;
    download(client, uri, write_file).await?;
    let archive_file = temp.reopen().map_err(|source| TigerError::Io {
        context: "failure opening downloaded TIGER archive".to_string(),
        source,
    })?;
    let archive = ZipArchive::new(archive_file).map_err(|source| TigerError::Zip {
        context: format!("invalid TIGER archive from {uri}"),
        source,
    })?;
    get_zip_filename(&archive, ".shp")?;
    get_zip_filename(&archive, ".dbf")?;
    match temp.persist_noclobber(cache_path) {
        Ok(_) => {}
        Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists || cache_path.exists() => {}
        Err(e) => {
            return Err(TigerError::Io {
                context: format!(
                    "failure publishing cached TIGER archive {}",
                    cache_path.display()
                ),
                source: e.error,
            })
        }
    }
    File::open(cache_path).map_err(|source| TigerError::Io {
        context: format!(
            "failure opening cached TIGER archive {}",
            cache_path.display()
        ),
        source,
    })
}

fn tiger_cache_path(uri: &str) -> Option<PathBuf> {
    let base_dir = std::env::var_os("BAMCENSUS_CACHE_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(|home| PathBuf::from(home).join(".cache").join("bamcensus"))
        })?;
    let relative = uri
        .strip_prefix(TigerResourceBuilder::TIGER_BASE_URL)
        .unwrap_or(uri)
        .trim_start_matches('/');
    Some(base_dir.join("tiger").join(relative))
}

fn into_geoid_and_geometry(
    shape: Shape,
    record: Record,
    lookup: &HashSet<&&Geoid>,
    tiger_uri: &TigerResource,
) -> Result<Option<(Geoid, Geometry)>, TigerError> {
    let geoid = get_geoid_from_record(&record, &tiger_uri.geoid_type)?;
    if lookup.contains(&&geoid) {
        let geometry: Geometry<f64> = shape.try_into().map_err(|source| TigerError::Shapefile {
            context: "could not convert shape into geometry".to_string(),
            source,
        })?;
        Ok(Some((geoid, geometry)))
    } else {
        Ok(None)
    }
}

const GEOID_COLUMN_NAMES: [&str; 3] = ["GEOID", "GEOID20", "GEOID10"];

/// attempts all three conventions for GEOID column names. order is:
/// 1. "GEOID"   - most general
/// 2. "GEOID20" - latest
/// 3. "GEOID10" - when general or latest is not present
pub(crate) fn get_geoid_from_record(
    record: &Record,
    geoid_type: &GeoidType,
) -> Result<Geoid, TigerError> {
    let field_name = GEOID_COLUMN_NAMES
        .iter()
        .find(|col| record.get(col).is_some())
        .ok_or_else(|| TigerError::MissingGeoidColumn {
            candidates: GEOID_COLUMN_NAMES.iter().join(","),
        })?;
    let field_value = record
        .get(field_name)
        .ok_or_else(|| TigerError::MissingGeoidColumn {
            candidates: GEOID_COLUMN_NAMES.iter().join(","),
        })?;
    let geoid = match field_value {
        dbase::FieldValue::Character(s) => match s {
            Some(geoid_string) => geoid_type.geoid_from_str(geoid_string)?,
            None => {
                return Err(TigerError::EmptyGeoidField {
                    field: (*field_name).to_string(),
                })
            }
        },
        _ => {
            return Err(TigerError::InvalidGeoidFieldType {
                field: (*field_name).to_string(),
                value: field_value.to_string(),
            })
        }
    };
    Ok(geoid)
}

async fn download(client: &RetryClient, uri: &str, write_file: File) -> Result<(), TigerError> {
    let write_file = &write_file;
    client
        .retry_transient(|| async move {
            write_file.set_len(0).map_err(|source| {
                TransientError::Permanent(TigerError::Io {
                    context: "failed to truncate temp zip file".to_string(),
                    source,
                })
            })?;
            (&*write_file).seek(SeekFrom::Start(0)).map_err(|source| {
                TransientError::Permanent(TigerError::Io {
                    context: "failed to rewind temp zip file".to_string(),
                    source,
                })
            })?;
            let attempt_file = write_file.try_clone().map_err(|source| {
                TransientError::Permanent(TigerError::Io {
                    context: "failed to clone temp zip file handle".to_string(),
                    source,
                })
            })?;
            let mut async_file = tokio::fs::File::from(attempt_file);

            let response = client.inner().get(uri).send().await.map_err(|source| {
                TransientError::Transient(TigerError::HttpMiddleware {
                    uri: uri.to_string(),
                    source,
                })
            })?;
            let status = response.status();
            if status == StatusCode::TOO_MANY_REQUESTS
                || status == StatusCode::REQUEST_TIMEOUT
                || status.is_server_error()
            {
                return Err(TransientError::Transient(TigerError::HttpStatus {
                    uri: uri.to_string(),
                    status: status.as_u16(),
                }));
            }
            let response = response.error_for_status().map_err(|source| {
                TransientError::Permanent(TigerError::Http {
                    uri: uri.to_string(),
                    source,
                })
            })?;
            let mut stream = response.bytes_stream();

            while let Some(buf) = stream.next().await {
                let item = buf.map_err(|source| {
                    TransientError::Transient(TigerError::Http {
                        uri: uri.to_string(),
                        source,
                    })
                })?;
                tokio::io::copy(&mut item.as_ref(), &mut async_file)
                    .await
                    .map_err(|source| {
                        TransientError::Permanent(TigerError::Io {
                            context: "failed to write response buffer".to_string(),
                            source,
                        })
                    })?;
            }

            async_file.flush().await.map_err(|source| {
                TransientError::Permanent(TigerError::Io {
                    context: "error closing async write connection to temp zip file".to_string(),
                    source,
                })
            })?;
            Ok(())
        })
        .await
}

fn get_zip_filename(archive: &ZipArchive<File>, suffix: &str) -> Result<String, TigerError> {
    let shp_filename = archive
        .file_names()
        .find_map(|s| match s {
            Ok(s) if s.ends_with(suffix) => Some(s),
            _ => None,
        })
        .ok_or_else(|| TigerError::MissingZipEntry {
            suffix: suffix.to_string(),
        })?;
    Ok(String::from(shp_filename))
}

fn zip_file_into_string(
    archive: &mut ZipArchive<File>,
    filename: &str,
) -> Result<Vec<u8>, TigerError> {
    let mut contents = Vec::new();
    let mut zipfile = archive
        .by_name(filename)
        .map_err(|source| TigerError::Zip {
            context: format!(
                "expected file {filename} cannot be retrieved by name from zip archive"
            ),
            source,
        })?;
    zipfile
        .read_to_end(&mut contents)
        .map_err(|source| TigerError::Io {
            context: format!("failure reading {filename} from zip archive"),
            source,
        })?;
    Ok(contents)
}

type TigerShapefileReader<'a> =
    Result<shapefile::Reader<Cursor<&'a Vec<u8>>, Cursor<&'a Vec<u8>>>, TigerError>;
fn create_shapefile_reader<'a>(
    shp_contents: &'a Vec<u8>,
    dbf_contents: &'a Vec<u8>,
) -> TigerShapefileReader<'a> {
    let shp_cursor = Cursor::new(shp_contents);
    let dbf_cursor = Cursor::new(dbf_contents);
    let shape_reader = ShapeReader::new(shp_cursor).map_err(|source| TigerError::Shapefile {
        context: "failure building shape reader".to_string(),
        source,
    })?;
    let database_reader = dbase::Reader::new(dbf_cursor).map_err(|source| TigerError::Dbase {
        context: "failure building dbf reader".to_string(),
        source,
    })?;
    let reader: shapefile::Reader<Cursor<&Vec<u8>>, Cursor<&Vec<u8>>> =
        shapefile::Reader::new(shape_reader, database_reader);
    Ok(reader)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpListener;
    use zip::write::SimpleFileOptions;

    fn archive_bytes() -> Vec<u8> {
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for name in ["test.shp", "test.dbf"] {
            archive
                .start_file(name, SimpleFileOptions::default())
                .unwrap();
            archive.write_all(b"fixture").unwrap();
        }
        archive.finish().unwrap().into_inner()
    }

    async fn serve_responses(
        status: &str,
        body: Vec<u8>,
        count: usize,
    ) -> (String, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let uri = format!("http://{}/archive.zip", listener.local_addr().unwrap());
        let status = status.to_string();
        let handle = tokio::spawn(async move {
            let mut sockets = Vec::new();
            for _ in 0..count {
                sockets.push(listener.accept().await.unwrap().0);
            }
            for mut socket in sockets {
                let mut reader = BufReader::new(&mut socket);
                let mut line = String::new();
                loop {
                    line.clear();
                    assert!(reader.read_line(&mut line).await.unwrap() > 0);
                    if line == "\r\n" {
                        break;
                    }
                }
                let headers = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                socket.write_all(headers.as_bytes()).await.unwrap();
                socket.write_all(&body).await.unwrap();
            }
        });
        (uri, handle)
    }

    #[tokio::test]
    async fn failed_responses_do_not_poison_cache() {
        let dir = tempfile::tempdir().unwrap();
        let client = RetryClient::default();
        for (status, body) in [
            ("404 Not Found", b"missing".to_vec()),
            ("200 OK", b"not a zip".to_vec()),
        ] {
            let (uri, server) = serve_responses(status, body, 1).await;
            let cache = dir.path().join("archive.zip");
            let result = get_or_download_cached(&client, &uri, &cache).await;
            assert!(result.is_err());
            assert!(!cache.exists());
            server.await.unwrap();
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        }
    }

    #[tokio::test]
    async fn concurrent_downloads_publish_a_complete_archive() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("archive.zip");
        let bytes = archive_bytes();
        let (uri, server) = serve_responses("200 OK", bytes.clone(), 2).await;
        let client = RetryClient::default();
        let (first, second) = tokio::join!(
            get_or_download_cached(&client, &uri, &cache),
            get_or_download_cached(&client, &uri, &cache)
        );
        first.unwrap();
        second.unwrap();
        server.await.unwrap();
        assert_eq!(fs::read(&cache).unwrap(), bytes);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[tokio::test]
    async fn retries_mid_stream_truncation_and_caches_complete_archive() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("archive.zip");
        let bytes = archive_bytes();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let uri = format!("http://{}/archive.zip", listener.local_addr().unwrap());

        let expected = bytes.clone();
        let server = tokio::spawn(async move {
            for attempt in 0..2 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut reader = BufReader::new(&mut socket);
                let mut line = String::new();
                loop {
                    line.clear();
                    assert!(reader.read_line(&mut line).await.unwrap() > 0);
                    if line == "\r\n" {
                        break;
                    }
                }
                let headers = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    expected.len()
                );
                socket.write_all(headers.as_bytes()).await.unwrap();
                if attempt == 0 {
                    socket.write_all(&expected[..10]).await.unwrap();
                } else {
                    socket.write_all(&expected).await.unwrap();
                }
            }
        });

        let client = RetryClient::default();
        get_or_download_cached(&client, &uri, &cache).await.unwrap();
        server.await.unwrap();
        assert_eq!(fs::read(&cache).unwrap(), bytes);

        let no_retry_dir = tempfile::tempdir().unwrap();
        let no_retry_cache = no_retry_dir.path().join("archive.zip");
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let no_retry_uri = format!("http://{}/archive.zip", listener.local_addr().unwrap());
        let partial = bytes[..10].to_vec();
        let full_len = bytes.len();
        let no_retry_server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(&mut socket);
            let mut line = String::new();
            loop {
                line.clear();
                assert!(reader.read_line(&mut line).await.unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
            }
            let headers = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {full_len}\r\nConnection: close\r\n\r\n"
            );
            socket.write_all(headers.as_bytes()).await.unwrap();
            socket.write_all(&partial).await.unwrap();
        });
        let no_retry_client = RetryClient::builder().with_max_retries(0).build();
        assert!(
            get_or_download_cached(&no_retry_client, &no_retry_uri, &no_retry_cache)
                .await
                .is_err()
        );
        no_retry_server.await.unwrap();
        assert!(!no_retry_cache.exists());
    }

    #[tokio::test]
    async fn persistent_503_respects_retry_budget() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        use std::time::Duration;

        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("archive.zip");
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let uri = format!("http://{}/archive.zip", listener.local_addr().unwrap());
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
        let result = get_or_download_cached(&client, &uri, &cache).await;
        assert!(result.is_err());
        assert_eq!(attempts.load(Ordering::SeqCst), 2);
        server.abort();
    }

    #[tokio::test]
    async fn connection_refused_returns_http_middleware_error(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        drop(listener);

        let dir = tempfile::tempdir()?;
        let cache = dir.path().join("archive.zip");
        let uri = format!("http://{addr}/archive.zip");
        let client = RetryClient::builder().with_max_retries(0).build();

        let result = get_or_download_cached(&client, &uri, &cache).await;
        assert!(matches!(result, Err(TigerError::HttpMiddleware { .. })));
        Ok(())
    }
}
