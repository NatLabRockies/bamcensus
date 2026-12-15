use reqwest_retry::policies::ExponentialBackoffBuilder;

pub const DEFAULT_MAX_RETRIES: u32 = 3;

/// Retry configuration for ACS, LODES, and TIGER HTTP requests.
#[derive(Default)]
pub enum RetryConfig {
    /// Do not install retry middleware.
    Disabled,
    /// Use the crate's default backoff with three retries (four total attempts).
    #[default]
    Default,
    /// Use caller-specified intervals, jitter, base, and retry count.
    Custom {
        builder: ExponentialBackoffBuilder,
        max_retries: u32,
    },
}
