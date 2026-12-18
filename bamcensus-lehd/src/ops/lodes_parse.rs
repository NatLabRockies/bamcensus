use crate::error::LehdError;
use crate::model::{OdJobSegment, OdRecord, OdRow, OdValue, RacRow, WacRow, WacSegment, WacValue};
use crate::ops::lodes_download::{format_sha256_hex, HashingReader};
use bamcensus_core::model::identifier::Geoid;
use csv::ReaderBuilder;
use flate2::read::GzDecoder;

/// Identifies which area-characteristics LODES table is being decoded.
#[derive(Clone, Copy)]
pub enum AreaKind {
    /// Workplace Area Characteristics (`w_geocode`).
    Wac,
    /// Residence Area Characteristics (`h_geocode`).
    Rac,
}

/// Verifies the computed SHA-256 digest against an expected `.csv.sha256sum` digest, if present.
fn verify_digest(
    actual: [u8; 32],
    expected: Option<[u8; 32]>,
    url: &str,
) -> Result<(), LehdError> {
    if let Some(expected_bytes) = expected {
        if actual != expected_bytes {
            return Err(LehdError::ChecksumMismatch {
                url: url.to_string(),
                expected: format_sha256_hex(&expected_bytes),
                actual: format_sha256_hex(&actual),
            });
        }
    }
    Ok(())
}

/// Decompresses and parses a LODES WAC or RAC `.csv.gz` payload while streaming its
/// decompressed CSV bytes through SHA-256 verification.
///
/// If `expected_sha256` is `Some`, verifies the digest after draining the gzip stream to EOF
/// and returns [`LehdError::ChecksumMismatch`] if it differs.
pub fn decode_area_csv(
    gzip_bytes: &[u8],
    expected_sha256: Option<[u8; 32]>,
    url: &str,
    wac_segments: &[WacSegment],
    kind: AreaKind,
) -> Result<Vec<(Geoid, Vec<WacValue>)>, LehdError> {
    let hashing_reader = HashingReader::new(GzDecoder::new(gzip_bytes));
    let mut reader = ReaderBuilder::new().from_reader(hashing_reader);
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

    let actual = reader
        .into_inner()
        .finalize()
        .map_err(|source| LehdError::Io {
            url: url.to_string(),
            source,
        })?;
    verify_digest(actual, expected_sha256, url)?;
    Ok(result)
}

/// Decompresses and parses a LODES Origin-Destination (OD) `.csv.gz` payload while
/// streaming its decompressed CSV bytes through SHA-256 verification.
///
/// If `expected_sha256` is `Some`, verifies the digest after draining the gzip stream to EOF
/// and returns [`LehdError::ChecksumMismatch`] if it differs.
pub fn decode_od_csv(
    gzip_bytes: &[u8],
    expected_sha256: Option<[u8; 32]>,
    url: &str,
    od_segments: &[OdJobSegment],
) -> Result<Vec<OdRecord>, LehdError> {
    let hashing_reader = HashingReader::new(GzDecoder::new(gzip_bytes));
    let mut reader = ReaderBuilder::new().from_reader(hashing_reader);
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

    let actual = reader
        .into_inner()
        .finalize()
        .map_err(|source| LehdError::Io {
            url: url.to_string(),
            source,
        })?;
    verify_digest(actual, expected_sha256, url)?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::ValueEnum;
    use flate2::{write::GzEncoder, Compression};
    use sha2::{Digest, Sha256};
    use std::io::Write;

    fn sample_wac_csv_and_gzip() -> (Vec<u8>, [u8; 32]) {
        let segments = WacSegment::value_variants();
        let mut writer = csv::Writer::from_writer(Vec::new());
        let mut header = vec!["w_geocode".to_string()];
        header.extend(segments.iter().map(ToString::to_string));
        header.push("createdate".to_string());
        writer.write_record(header).unwrap();
        let mut row = vec!["440010001001001".to_string()];
        row.extend(segments.iter().map(|_| "10".to_string()));
        row.push("20200101".to_string());
        writer.write_record(row).unwrap();

        let csv = writer.into_inner().unwrap();
        let digest: [u8; 32] = Sha256::digest(&csv).into();
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(&csv).unwrap();
        (gz.finish().unwrap(), digest)
    }

    #[test]
    fn decode_area_csv_verifies_matching_and_mismatched_checksums() {
        let (gzip_bytes, digest) = sample_wac_csv_and_gzip();
        let rows = decode_area_csv(
            &gzip_bytes,
            Some(digest),
            "http://example/ri_wac.csv.gz",
            &[WacSegment::C000],
            AreaKind::Wac,
        )
        .unwrap();
        assert_eq!(rows.len(), 1);

        let mut wrong = digest;
        wrong[0] ^= 0xff;
        let err = decode_area_csv(
            &gzip_bytes,
            Some(wrong),
            "http://example/ri_wac.csv.gz",
            &[WacSegment::C000],
            AreaKind::Wac,
        )
        .unwrap_err();
        assert!(matches!(err, LehdError::ChecksumMismatch { .. }), "{err}");
    }
}
