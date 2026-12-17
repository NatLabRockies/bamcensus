use crate::error::TigerError;
use crate::model::{
    TigerAttributes, TigerFeature, TigerFieldValue, TigerResource, TigerResourceBuilder,
};
use bamcensus_core::model::identifier::Geoid;
use bamcensus_core::model::identifier::GeoidType;
use bamcensus_core::ops::http::{RetryClient, TransientError};
use futures::{stream, StreamExt};
use geo_types::Geometry;
use geozero::error::GeozeroError;
use geozero::geo_types::GeoWriter;
use geozero::shp::ShpReader;
use geozero::{ColumnValue, FeatureProcessor, GeomProcessor, PropertyProcessor};
use itertools::Itertools;
use kdam::BarExt;
use log;
use reqwest::StatusCode;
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
    let results = run_with_options(client, builder, geoids, false).await?;
    Ok(results
        .into_iter()
        .map(|res| {
            res.map(|features| {
                features
                    .into_iter()
                    .map(|f| (f.geoid, f.geometry))
                    .collect()
            })
        })
        .collect())
}

/// Runs TIGER/Lines downloads for the target geoids, optionally retaining all
/// DBF attributes from each matched feature.
pub async fn run_with_options(
    client: &RetryClient,
    builder: &TigerResourceBuilder,
    geoids: &[&Geoid],
    keep_tiger_fields: bool,
) -> Result<Vec<Result<Vec<TigerFeature>, TigerError>>, TigerError> {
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
            let result = read_resource(
                client,
                &tiger,
                keep_tiger_fields,
                |geoid, geometry, attributes| {
                    if lookup.contains(&&geoid) {
                        Ok(Some(TigerFeature {
                            geoid,
                            geometry,
                            attributes,
                        }))
                    } else {
                        Ok(None)
                    }
                },
            )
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

pub(crate) async fn read_resource<T, F>(
    client: &RetryClient,
    resource: &TigerResource,
    keep_tiger_fields: bool,
    select: F,
) -> Result<Vec<T>, TigerError>
where
    F: FnMut(Geoid, Geometry<f64>, Option<TigerAttributes>) -> Result<Option<T>, TigerError>,
{
    let file = get_or_download_tiger_zip(client, &resource.uri).await?;
    let mut archive = ZipArchive::new(file).map_err(|source| TigerError::Zip {
        context: format!("failure reading TIGER archive {}", resource.uri),
        source,
    })?;
    let shp_filename = get_zip_filename(&archive, ".shp")?;
    let dbf_filename = get_zip_filename(&archive, ".dbf")?;
    let shp_contents = zip_file_into_string(&mut archive, &shp_filename)?;
    let dbf_contents = zip_file_into_string(&mut archive, &dbf_filename)?;
    let mut reader =
        ShpReader::new(Cursor::new(&shp_contents)).map_err(|source| TigerError::Shapefile {
            context: "failure building shape reader".to_string(),
            source,
        })?;
    reader
        .add_dbf_source(Cursor::new(&dbf_contents))
        .map_err(|source| TigerError::Shapefile {
            context: "failure building dbf reader".to_string(),
            source,
        })?;

    let mut collector = TigerFeatureCollector::new(resource.geoid_type, keep_tiger_fields, select);
    let mut shp_err = None;
    {
        let iter =
            reader
                .iter_features(&mut collector)
                .map_err(|source| TigerError::Shapefile {
                    context: "failure iterating shapefile features".to_string(),
                    source,
                })?;
        for row in iter {
            if let Err(source) = row {
                shp_err = Some(source);
                break;
            }
        }
    }
    if let Some(err) = collector.error.take() {
        return Err(err);
    }
    if let Some(source) = shp_err {
        return Err(TigerError::Shapefile {
            context: "failure reading shapefile shape/record".to_string(),
            source,
        });
    }
    Ok(collector.results)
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

const GEOID_COLUMN_NAMES: [&str; 3] = ["GEOID", "GEOID20", "GEOID10"];

struct TigerFeatureCollector<T, F> {
    geoid_type: GeoidType,
    keep_tiger_fields: bool,
    select: F,
    geo_writer: GeoWriter,
    best_geoid_rank: Option<usize>,
    geoid_field: Option<String>,
    geoid_value: Option<Result<String, String>>,
    attributes: Option<TigerAttributes>,
    results: Vec<T>,
    error: Option<TigerError>,
}

impl<T, F> TigerFeatureCollector<T, F> {
    fn new(geoid_type: GeoidType, keep_tiger_fields: bool, select: F) -> Self {
        Self {
            geoid_type,
            keep_tiger_fields,
            select,
            geo_writer: GeoWriter::new(),
            best_geoid_rank: None,
            geoid_field: None,
            geoid_value: None,
            attributes: None,
            results: Vec::new(),
            error: None,
        }
    }

    fn resolve_geoid(&self) -> Result<Geoid, TigerError> {
        let (Some(field), Some(value)) = (&self.geoid_field, &self.geoid_value) else {
            return Err(TigerError::MissingGeoidColumn {
                candidates: GEOID_COLUMN_NAMES.iter().join(","),
            });
        };
        match value {
            Ok(s) if s.is_empty() => Err(TigerError::EmptyGeoidField {
                field: field.clone(),
            }),
            Ok(s) => Ok(self.geoid_type.geoid_from_str(s)?),
            Err(found) => Err(TigerError::InvalidGeoidFieldType {
                field: field.clone(),
                value: found.clone(),
            }),
        }
    }
}

impl<T, F> GeomProcessor for TigerFeatureCollector<T, F> {
    fn xy(&mut self, x: f64, y: f64, idx: usize) -> geozero::error::Result<()> {
        self.geo_writer.xy(x, y, idx)
    }
    fn coordinate(
        &mut self,
        x: f64,
        y: f64,
        z: Option<f64>,
        m: Option<f64>,
        t: Option<f64>,
        tm: Option<u64>,
        idx: usize,
    ) -> geozero::error::Result<()> {
        self.geo_writer.coordinate(x, y, z, m, t, tm, idx)
    }
    fn point_begin(&mut self, idx: usize) -> geozero::error::Result<()> {
        self.geo_writer.point_begin(idx)
    }
    fn point_end(&mut self, idx: usize) -> geozero::error::Result<()> {
        self.geo_writer.point_end(idx)
    }
    fn multipoint_begin(&mut self, size: usize, idx: usize) -> geozero::error::Result<()> {
        self.geo_writer.multipoint_begin(size, idx)
    }
    fn multipoint_end(&mut self, idx: usize) -> geozero::error::Result<()> {
        self.geo_writer.multipoint_end(idx)
    }
    fn linestring_begin(
        &mut self,
        tagged: bool,
        size: usize,
        idx: usize,
    ) -> geozero::error::Result<()> {
        self.geo_writer.linestring_begin(tagged, size, idx)
    }
    fn linestring_end(&mut self, tagged: bool, idx: usize) -> geozero::error::Result<()> {
        self.geo_writer.linestring_end(tagged, idx)
    }
    fn multilinestring_begin(&mut self, size: usize, idx: usize) -> geozero::error::Result<()> {
        self.geo_writer.multilinestring_begin(size, idx)
    }
    fn multilinestring_end(&mut self, idx: usize) -> geozero::error::Result<()> {
        self.geo_writer.multilinestring_end(idx)
    }
    fn polygon_begin(
        &mut self,
        tagged: bool,
        size: usize,
        idx: usize,
    ) -> geozero::error::Result<()> {
        self.geo_writer.polygon_begin(tagged, size, idx)
    }
    fn polygon_end(&mut self, tagged: bool, idx: usize) -> geozero::error::Result<()> {
        self.geo_writer.polygon_end(tagged, idx)
    }
    fn multipolygon_begin(&mut self, size: usize, idx: usize) -> geozero::error::Result<()> {
        self.geo_writer.multipolygon_begin(size, idx)
    }
    fn multipolygon_end(&mut self, idx: usize) -> geozero::error::Result<()> {
        self.geo_writer.multipolygon_end(idx)
    }
    fn geometrycollection_begin(&mut self, size: usize, idx: usize) -> geozero::error::Result<()> {
        self.geo_writer.geometrycollection_begin(size, idx)
    }
    fn geometrycollection_end(&mut self, idx: usize) -> geozero::error::Result<()> {
        self.geo_writer.geometrycollection_end(idx)
    }
}

impl<T, F> PropertyProcessor for TigerFeatureCollector<T, F> {
    fn property(
        &mut self,
        _idx: usize,
        name: &str,
        value: &ColumnValue<'_>,
    ) -> geozero::error::Result<bool> {
        if let Some(rank) = GEOID_COLUMN_NAMES.iter().position(|col| *col == name) {
            if self.best_geoid_rank.is_none_or(|best| rank < best) {
                self.best_geoid_rank = Some(rank);
                self.geoid_field = Some(name.to_string());
                self.geoid_value = Some(match value {
                    ColumnValue::String(s) => Ok((*s).to_string()),
                    other => Err(other.to_string()),
                });
            }
        }
        if let Some(attrs) = self.attributes.as_mut() {
            attrs.insert(name.to_string(), TigerFieldValue::from(value));
        }
        Ok(false)
    }
}

impl<T, F> FeatureProcessor for TigerFeatureCollector<T, F>
where
    F: FnMut(Geoid, Geometry<f64>, Option<TigerAttributes>) -> Result<Option<T>, TigerError>,
{
    fn feature_begin(&mut self, _idx: u64) -> geozero::error::Result<()> {
        let _ = self.geo_writer.take_geometry();
        self.best_geoid_rank = None;
        self.geoid_field = None;
        self.geoid_value = None;
        self.attributes = if self.keep_tiger_fields {
            Some(TigerAttributes::new())
        } else {
            None
        };
        Ok(())
    }

    fn feature_end(&mut self, _idx: u64) -> geozero::error::Result<()> {
        if self.error.is_some() {
            return Ok(());
        }
        let geoid = match self.resolve_geoid() {
            Ok(geoid) => geoid,
            Err(err) => {
                let msg = err.to_string();
                self.error = Some(err);
                return Err(GeozeroError::Feature(msg));
            }
        };
        let Some(geometry) = self.geo_writer.take_geometry() else {
            return Err(GeozeroError::GeometryFormat);
        };
        let attributes = self.attributes.take();
        match (self.select)(geoid, geometry, attributes) {
            Ok(Some(selected)) => self.results.push(selected),
            Ok(None) => {}
            Err(err) => {
                let msg = err.to_string();
                self.error = Some(err);
                return Err(GeozeroError::Feature(msg));
            }
        }
        Ok(())
    }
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

    #[tokio::test]
    async fn read_resource_retains_all_dbf_fields_when_requested() {
        use geo::{polygon, Polygon};
        use shapefile::dbase::{FieldValue, Record, TableWriterBuilder};

        let dir = tempfile::tempdir().unwrap();
        let shp_path = dir.path().join("county.shp");
        let fields = TableWriterBuilder::new()
            .add_character_field("GEOID".try_into().unwrap(), 16)
            .add_character_field("NAME".try_into().unwrap(), 32)
            .add_numeric_field("ALAND".try_into().unwrap(), 14, 0);
        {
            let mut writer = shapefile::Writer::from_path(&shp_path, fields).unwrap();
            let mut record = Record::default();
            record.insert(
                "GEOID".to_string(),
                FieldValue::Character(Some("08031".to_string())),
            );
            record.insert(
                "NAME".to_string(),
                FieldValue::Character(Some("Denver".to_string())),
            );
            record.insert(
                "ALAND".to_string(),
                FieldValue::Numeric(Some(397_000_000.0)),
            );
            let poly: Polygon<f64> = polygon![
                (x: -105.0, y: 39.0),
                (x: -104.0, y: 39.0),
                (x: -104.0, y: 40.0),
                (x: -105.0, y: 39.0),
            ];
            writer
                .write_shape_and_record(&shapefile::Polygon::from(poly), &record)
                .unwrap();
        }

        let mut zip_buf = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for ext in ["shp", "dbf"] {
            zip_buf
                .start_file(format!("county.{ext}"), SimpleFileOptions::default())
                .unwrap();
            zip_buf
                .write_all(&fs::read(shp_path.with_extension(ext)).unwrap())
                .unwrap();
        }
        let body = zip_buf.finish().unwrap().into_inner();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let uri = format!(
            "http://{}/tiger-fields-test-{}.zip",
            listener.local_addr().unwrap(),
            std::process::id()
        );
        let server = tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut reader = BufReader::new(&mut socket);
                let mut line = String::new();
                loop {
                    line.clear();
                    if reader.read_line(&mut line).await.unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                }
                let headers = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                socket.write_all(headers.as_bytes()).await.unwrap();
                socket.write_all(&body).await.unwrap();
            }
        });
        let resource = TigerResource::new(uri.clone(), GeoidType::County, None);
        let client = RetryClient::default();

        let without_attrs = read_resource(&client, &resource, false, |geoid, geom, attrs| {
            Ok(Some((geoid, geom, attrs)))
        })
        .await
        .unwrap();
        assert_eq!(without_attrs.len(), 1);
        assert!(without_attrs[0].2.is_none());

        let with_attrs = read_resource(&client, &resource, true, |geoid, geom, attrs| {
            Ok(Some((geoid, geom, attrs)))
        })
        .await
        .unwrap();
        assert_eq!(with_attrs.len(), 1);
        let attrs = with_attrs[0].2.as_ref().unwrap();
        assert_eq!(
            attrs.get("GEOID"),
            Some(&TigerFieldValue::String("08031".to_string()))
        );
        assert_eq!(
            attrs.get("NAME"),
            Some(&TigerFieldValue::String("Denver".to_string()))
        );
        assert_eq!(
            attrs.get("ALAND"),
            Some(&TigerFieldValue::Float(397_000_000.0))
        );

        server.abort();
        if let Some(cache_path) = tiger_cache_path(&uri) {
            let _ = fs::remove_file(cache_path);
        }
    }
}
