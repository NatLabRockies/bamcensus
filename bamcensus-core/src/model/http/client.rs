use super::{RetryBuilder, RetryConfig, DEFAULT_MAX_RETRIES};
use crate::ops::http::{retry_transient_with, TransientError};
use reqwest::Client;
use reqwest_middleware::{ClientBuilder, ClientWithMiddleware};
use reqwest_retry::{policies::ExponentialBackoff, RetryTransientMiddleware};
use std::future::Future;
use std::ops::Deref;

/// HTTP client paired with its retry policy so both request-level middleware
/// and body-streaming retries share the same configuration.
#[derive(Clone)]
pub struct RetryClient {
    client: ClientWithMiddleware,
    policy: Option<ExponentialBackoff>,
}

impl Default for RetryClient {
    fn default() -> Self {
        Self::new(RetryConfig::Default)
    }
}

impl Deref for RetryClient {
    type Target = ClientWithMiddleware;

    fn deref(&self) -> &Self::Target {
        &self.client
    }
}

impl From<ClientWithMiddleware> for RetryClient {
    fn from(client: ClientWithMiddleware) -> Self {
        Self {
            client,
            policy: None,
        }
    }
}

impl RetryClient {
    /// Start building a [`RetryClient`] with custom backoff settings.
    pub fn builder() -> RetryBuilder {
        RetryBuilder::new()
    }

    /// Build a [`RetryClient`] with disabled, default, or custom retries.
    pub fn new(retries: RetryConfig) -> Self {
        Self::from_client(Client::new(), retries)
    }

    /// Preserve an existing [`reqwest::Client`]'s transport settings and
    /// configure retries for both middleware and streaming operations.
    pub fn from_client(client: Client, retries: RetryConfig) -> Self {
        let builder = ClientBuilder::new(client);
        let policy = match retries {
            RetryConfig::Disabled => {
                return Self {
                    client: builder.build(),
                    policy: None,
                }
            }
            RetryConfig::Default => {
                ExponentialBackoff::builder().build_with_max_retries(DEFAULT_MAX_RETRIES)
            }
            RetryConfig::Custom {
                builder,
                max_retries,
            } => builder.build_with_max_retries(max_retries),
        };
        let client = builder
            .with(RetryTransientMiddleware::new_with_policy(policy.clone()))
            .build();
        Self {
            client,
            policy: Some(policy),
        }
    }

    /// Build a [`RetryClient`] with default exponential backoff and `max_retries`
    /// retries after the initial attempt.
    pub fn with_max_retries(max_retries: u32) -> Self {
        Self::with_max_retries_from(Client::new(), max_retries)
    }

    /// Wrap an existing [`reqwest::Client`] with default exponential backoff and
    /// `max_retries` retries after the initial attempt.
    pub fn with_max_retries_from(client: Client, max_retries: u32) -> Self {
        Self::from_client(
            client,
            RetryConfig::Custom {
                builder: ExponentialBackoff::builder(),
                max_retries,
            },
        )
    }

    /// Build a [`RetryClient`] from an optional CLI/config retry count, falling
    /// back to [`DEFAULT_MAX_RETRIES`] when `None`.
    pub fn from_optional_max_retries(max_retries: Option<u32>) -> Self {
        match max_retries {
            Some(n) => Self::with_max_retries(n),
            None => Self::default(),
        }
    }

    /// Access the underlying [`ClientWithMiddleware`].
    pub fn inner(&self) -> &ClientWithMiddleware {
        &self.client
    }

    /// Retry an async operation using this client's configured retry policy
    /// when it returns [`TransientError::Transient`].
    pub async fn retry_transient<T, E, F, Fut>(&self, mut op: F) -> Result<T, E>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = Result<T, TransientError<E>>>,
    {
        match &self.policy {
            Some(policy) => retry_transient_with(policy, op).await,
            None => match op().await {
                Ok(val) => Ok(val),
                Err(TransientError::Transient(err) | TransientError::Permanent(err)) => Err(err),
            },
        }
    }
}
