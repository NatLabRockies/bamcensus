use super::{RetryClient, RetryConfig, DEFAULT_MAX_RETRIES};
use reqwest::Client;
use reqwest_retry::{
    policies::{ExponentialBackoff, ExponentialBackoffBuilder},
    Jitter,
};
use std::time::Duration;

/// Builder for [`RetryConfig::Custom`] and [`RetryClient`].
pub struct RetryBuilder {
    client: Option<Client>,
    backoff: ExponentialBackoffBuilder,
    max_retries: u32,
}

impl Default for RetryBuilder {
    fn default() -> Self {
        Self {
            client: None,
            backoff: ExponentialBackoff::builder(),
            max_retries: DEFAULT_MAX_RETRIES,
        }
    }
}

impl RetryBuilder {
    /// Create a new [`RetryBuilder`] initialized with [`DEFAULT_MAX_RETRIES`]
    /// and default exponential backoff settings.
    pub fn new() -> Self {
        Self::default()
    }

    /// Supply an existing [`reqwest::Client`] whose transport settings will be
    /// preserved when building the [`RetryClient`].
    pub fn with_client(mut self, client: Client) -> Self {
        self.client = Some(client);
        self
    }

    /// Set the minimum and maximum retry intervals for exponential backoff.
    pub fn with_retry_bounds(
        mut self,
        min_retry_interval: Duration,
        max_retry_interval: Duration,
    ) -> Self {
        self.backoff = self
            .backoff
            .retry_bounds(min_retry_interval, max_retry_interval);
        self
    }

    /// Set the exponential backoff base.
    pub fn with_base(mut self, base: u32) -> Self {
        self.backoff = self.backoff.base(base);
        self
    }

    /// Set the jitter strategy for backoff delays.
    pub fn with_jitter(mut self, jitter: Jitter) -> Self {
        self.backoff = self.backoff.jitter(jitter);
        self
    }

    /// Set the maximum number of retry attempts after the initial request.
    pub fn with_max_retries(mut self, max_retries: u32) -> Self {
        self.max_retries = max_retries;
        self
    }

    /// Set the maximum number of retry attempts when provided, preserving the
    /// current value when `None`.
    pub fn with_optional_max_retries(mut self, max_retries: Option<u32>) -> Self {
        if let Some(max_retries) = max_retries {
            self.max_retries = max_retries;
        }
        self
    }

    /// Build a [`RetryConfig::Custom`] from this builder's backoff and retry count.
    pub fn build_config(self) -> RetryConfig {
        RetryConfig::Custom {
            builder: self.backoff,
            max_retries: self.max_retries,
        }
    }

    /// Build a [`RetryClient`] from this builder's configuration.
    pub fn build(self) -> RetryClient {
        let client = self.client.unwrap_or_default();
        RetryClient::from_client(
            client,
            RetryConfig::Custom {
                builder: self.backoff,
                max_retries: self.max_retries,
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::http::TransientError;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    #[tokio::test]
    async fn retry_builder_configures_custom_retry_count() {
        let client = RetryBuilder::new()
            .with_retry_bounds(Duration::from_millis(1), Duration::from_millis(10))
            .with_base(2)
            .with_jitter(Jitter::None)
            .with_max_retries(2)
            .build();

        let attempts = Arc::new(AtomicUsize::new(0));
        let err: Result<(), &str> = client
            .retry_transient(|| {
                attempts.fetch_add(1, Ordering::SeqCst);
                async { Err(TransientError::Transient("drop")) }
            })
            .await;
        assert_eq!(err.unwrap_err(), "drop");
        assert_eq!(attempts.load(Ordering::SeqCst), 3);
    }
}
