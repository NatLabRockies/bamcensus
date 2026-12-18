use crate::error::LehdError;
use crate::model::{ChecksumPolicy, LodesQuery};
use bamcensus_core::ops::http::{RetryClient, TransientError};
use sha2::{Digest, Sha256};
use std::io::{self, Read};

/// A `Read` wrapper that incrementally hashes all bytes read using SHA-256.
pub struct HashingReader<R: Read> {
    inner: R,
    hasher: Sha256,
}

impl<R: Read> HashingReader<R> {
    /// Creates a new [`HashingReader`] wrapping `inner`.
    pub fn new(inner: R) -> Self {
        Self {
            inner,
            hasher: Sha256::new(),
        }
    }

    /// Drains any remaining bytes to EOF and returns the final SHA-256 digest.
    pub fn finalize(mut self) -> io::Result<[u8; 32]> {
        let mut buf = [0u8; 8192];
        loop {
            let n = self.read(&mut buf)?;
            if n == 0 {
                break;
            }
        }
        Ok(self.hasher.finalize().into())
    }
}

impl<R: Read> Read for HashingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        if n > 0 {
            self.hasher.update(&buf[..n]);
        }
        Ok(n)
    }
}

/// Formats a 32-byte SHA-256 digest as a 64-character lowercase hexadecimal string.
pub fn format_sha256_hex(digest: &[u8; 32]) -> String {
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Derives the `.csv.sha256sum` URL corresponding to a LODES `.csv.gz` download URL.
///
/// Returns `None` if `data_url` does not end with `.csv.gz`.
pub fn checksum_url(data_url: &str) -> Option<String> {
    data_url
        .strip_suffix(".csv.gz")
        .map(|stem| format!("{stem}.csv.sha256sum"))
}

/// Parses the 64-character SHA-256 hex digest from the first whitespace-delimited token
/// of a `.sha256sum` file body.
pub fn parse_sha256sum(url: &str, body: &str) -> Result<[u8; 32], LehdError> {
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
    let (chunks, _) = hex_str.as_bytes().as_chunks::<2>();
    for (i, chunk) in chunks.iter().enumerate() {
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

/// Validates before issuing any network requests that all queries support checksum
/// verification when [`ChecksumPolicy::Strict`] is enabled.
///
/// Returns [`LehdError::UnsupportedChecksums`] for LODES7 or earlier editions.
pub fn validate_checksum_support(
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

async fn fetch_gzip_bytes_once(
    client: &RetryClient,
    url: &str,
) -> Result<Option<Vec<u8>>, TransientError<LehdError>> {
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

    let bytes = res.bytes().await.map_err(|source| {
        TransientError::Transient(LehdError::Http {
            url: url.to_string(),
            source,
        })
    })?;
    Ok(Some(bytes.to_vec()))
}

async fn fetch_sha256_checksum_once(
    client: &RetryClient,
    url: &str,
) -> Result<Option<[u8; 32]>, TransientError<LehdError>> {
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
}

/// Fetches a LODES `.csv.gz` file concurrently with its `.csv.sha256sum` file (when applicable),
/// then runs `decode_fn` with the downloaded bytes and optional expected SHA-256 digest.
///
/// Transient HTTP failures and [`LehdError::ChecksumMismatch`] are retried using `client`'s
/// retry policy without nesting retry loops.
pub async fn fetch_and_verify<T, F>(
    client: &RetryClient,
    url: &str,
    checksum_policy: ChecksumPolicy,
    decode_fn: F,
) -> Result<Option<T>, LehdError>
where
    F: Fn(&[u8], Option<[u8; 32]>) -> Result<T, LehdError>,
{
    let decode_fn = &decode_fn;
    client
        .retry_transient(|| async move {
            let checksum_url_opt = checksum_url(url);
            let (gzip_res, checksum_res) = match checksum_url_opt.as_deref() {
                Some(c_url) => {
                    let (g, c) = tokio::join!(
                        fetch_gzip_bytes_once(client, url),
                        fetch_sha256_checksum_once(client, c_url),
                    );
                    (g, Some(c))
                }
                None => (fetch_gzip_bytes_once(client, url).await, None),
            };

            let Some(gzip_bytes) = gzip_res? else {
                return Ok(None);
            };

            let expected_sha256 = match (checksum_res, checksum_url_opt) {
                (Some(res), Some(c_url)) => match res? {
                    Some(digest) => Some(digest),
                    None if checksum_policy.is_strict() => {
                        return Err(TransientError::Permanent(LehdError::ChecksumMissing {
                            url: c_url,
                        }));
                    }
                    None => None,
                },
                _ => None,
            };

            match decode_fn(&gzip_bytes, expected_sha256) {
                Ok(parsed) => Ok(Some(parsed)),
                Err(err @ LehdError::ChecksumMismatch { .. }) => {
                    Err(TransientError::Transient(err))
                }
                Err(err) => Err(TransientError::Permanent(err)),
            }
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{LodesDataset, LodesEdition, LodesJobType, WorkplaceSegment};
    use bamcensus_core::model::identifier::Geoid;
    use std::io::Cursor;

    #[test]
    fn checksum_url_replaces_csv_gz_suffix() {
        assert_eq!(
            checksum_url("https://example.org/ri_wac_S000_JT00_2022.csv.gz").as_deref(),
            Some("https://example.org/ri_wac_S000_JT00_2022.csv.sha256sum")
        );
        assert_eq!(checksum_url("https://example.org/other.zip"), None);
    }

    #[test]
    fn parse_sha256sum_accepts_standard_format_and_rejects_invalid() {
        let valid = "e40285c3b318069e328aaeb7772af2d0cb4a4e245a5bce321bf3b8479bd1d288  ri_wac_S000_JT00_2002.csv\n";
        let digest = parse_sha256sum("http://example/sum", valid).unwrap();
        assert_eq!(
            format_sha256_hex(&digest),
            "e40285c3b318069e328aaeb7772af2d0cb4a4e245a5bce321bf3b8479bd1d288"
        );

        assert!(parse_sha256sum("http://example/sum", "").is_err());
        assert!(parse_sha256sum("http://example/sum", "abcd  file.csv").is_err());
        let bad_hex = "z".repeat(64);
        assert!(parse_sha256sum("http://example/sum", &bad_hex).is_err());
    }

    #[test]
    fn hashing_reader_hashes_all_bytes_including_trailing_drain() {
        let payload = b"col1,col2\n1,2\n";
        let expected: [u8; 32] = Sha256::digest(payload).into();

        let mut reader = HashingReader::new(Cursor::new(payload));
        let mut partial = [0u8; 5];
        reader.read_exact(&mut partial).unwrap();
        let actual = reader.finalize().unwrap();
        assert_eq!(actual, expected);
    }

    #[test]
    fn validate_checksum_support_rejects_lodes7_in_strict_mode() {
        let geoid = Geoid::try_from("44").unwrap();
        let lodes7 = LodesDataset::WAC {
            edition: LodesEdition::Lodes7,
            job_type: LodesJobType::JT00,
            segment: WorkplaceSegment::S000,
            year: 2016,
        };
        let query = lodes7.create_query(&geoid).unwrap();

        assert!(validate_checksum_support(&[query], ChecksumPolicy::BestEffort).is_ok());
        let err = validate_checksum_support(&[query], ChecksumPolicy::Strict).unwrap_err();
        assert!(
            matches!(
                err,
                LehdError::UnsupportedChecksums {
                    edition: LodesEdition::Lodes7
                }
            ),
            "unexpected error: {err}"
        );
    }
}
