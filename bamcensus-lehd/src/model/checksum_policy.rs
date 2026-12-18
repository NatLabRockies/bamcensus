/// Policy controlling SHA-256 checksum verification for LODES downloads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChecksumPolicy {
    /// Verify against `.csv.sha256sum` when available; skip verification if missing (404).
    #[default]
    BestEffort,
    /// Require `.csv.sha256sum` verification: fail fast on editions without checksums
    /// (LODES7 or earlier) and fail if a checksum file is missing (404).
    Strict,
}

impl ChecksumPolicy {
    pub fn from_strict(strict: bool) -> Self {
        if strict {
            Self::Strict
        } else {
            Self::BestEffort
        }
    }

    pub fn is_strict(self) -> bool {
        matches!(self, Self::Strict)
    }
}
