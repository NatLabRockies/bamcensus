use reqwest::Client;
use reqwest_middleware::ClientBuilder;
pub use reqwest_middleware::ClientWithMiddleware;
use reqwest_retry::{RetryDecision, RetryPolicy, RetryTransientMiddleware};
pub use reqwest_retry::{
    policies::{ExponentialBackoff, ExponentialBackoffBuilder},
    Jitter,
};
use std::future::Future;
use std::ops::Deref;
use std::time::SystemTime;

pub const DEFAULT_MAX_RETRIES: u32 = 3;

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

/// Error classification for [`retry_transient`] and [`retry_transient_with`].
#[derive(Debug)]
pub enum TransientError<E> {
    /// Failure that may succeed on a subsequent attempt (e.g. mid-stream drop).
    Transient(E),
    /// Non-retryable failure (e.g. HTTP 404 or local I/O error).
    Permanent(E),
}

/// Retry an async operation with exponential backoff when it returns
/// [`TransientError::Transient`], using [`DEFAULT_MAX_RETRIES`].
pub async fn retry_transient<T, E, F, Fut>(op: F) -> Result<T, E>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, TransientError<E>>>,
{
    let policy = ExponentialBackoff::builder().build_with_max_retries(DEFAULT_MAX_RETRIES);
    retry_transient_with(&policy, op).await
}

/// Retry an async operation with a caller-provided [`RetryPolicy`] when it
/// returns [`TransientError::Transient`].
pub async fn retry_transient_with<T, E, P, F, Fut>(policy: &P, mut op: F) -> Result<T, E>
where
    P: RetryPolicy,
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, TransientError<E>>>,
{
    let started_at = SystemTime::now();
    let mut past_retries = 0;
    loop {
        match op().await {
            Ok(val) => return Ok(val),
            Err(TransientError::Permanent(err)) => return Err(err),
            Err(TransientError::Transient(err)) => {
                match policy.should_retry(started_at, past_retries) {
                    RetryDecision::Retry { execute_after } => {
                        past_retries += 1;
                        if let Ok(delay) = execute_after.duration_since(SystemTime::now()) {
                            tokio::time::sleep(delay).await;
                        }
                    }
                    RetryDecision::DoNotRetry => return Err(err),
                }
            }
        }
    }
}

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
/// Build an HTTP client with disabled, default, or custom retries.
///
/// ```
/// use bamcensus_core::ops::http::{build_client, ExponentialBackoff, RetryConfig};
/// use std::time::Duration;
///
/// let no_retry = build_client(RetryConfig::Disabled);
/// let defaults = build_client(RetryConfig::Default);
/// let custom = build_client(RetryConfig::Custom {
///     builder: ExponentialBackoff::builder()
///         .retry_bounds(Duration::from_millis(500), Duration::from_secs(30))
///         .base(2),
///     max_retries: 5,
/// });
/// ```
pub fn build_client(retries: RetryConfig) -> ClientWithMiddleware {
    build_client_from(Client::new(), retries)
}

/// Preserve an existing client's transport settings and configure retries.
pub fn build_client_from(client: Client, retries: RetryConfig) -> ClientWithMiddleware {
    let builder = ClientBuilder::new(client);
    let policy = match retries {
        RetryConfig::Disabled => return builder.build(),
        RetryConfig::Default => {
            ExponentialBackoff::builder().build_with_max_retries(DEFAULT_MAX_RETRIES)
        }
        RetryConfig::Custom {
            builder,
            max_retries,
        } => builder.build_with_max_retries(max_retries),
    };
    builder
        .with(RetryTransientMiddleware::new_with_policy(policy))
        .build()
}

/// Builds a `ClientWithMiddleware` configured with exponential-backoff retries
/// for transient HTTP and network failures.
pub fn build_retry_client() -> ClientWithMiddleware {
    build_client(RetryConfig::Default)
}

/// Wraps an existing `reqwest::Client` in a `ClientWithMiddleware` configured
/// with exponential-backoff retries for up to `max_retries` retries after
/// the initial attempt. Use [`build_client_from`] to customize the backoff.
pub fn build_retry_client_from(client: Client, max_retries: u32) -> ClientWithMiddleware {
    build_client_from(
        client,
        RetryConfig::Custom {
            builder: ExponentialBackoff::builder(),
            max_retries,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    use std::time::Duration;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn retries_transient_server_errors_and_succeeds() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let attempts = Arc::new(AtomicUsize::new(0));
        let server_attempts = attempts.clone();

        let server = tokio::spawn(async move {
            for attempt in 0..3 {
                let (mut socket, _) = listener.accept().await.unwrap();
                server_attempts.fetch_add(1, Ordering::SeqCst);
                let mut reader = BufReader::new(&mut socket);
                let mut line = String::new();
                loop {
                    line.clear();
                    assert!(reader.read_line(&mut line).await.unwrap() > 0);
                    if line == "\r\n" {
                        break;
                    }
                }
                let response = if attempt < 2 {
                    "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                } else {
                    "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok"
                };
                socket.write_all(response.as_bytes()).await.unwrap();
            }
        });

        let client = build_client(RetryConfig::Custom {
            builder: ExponentialBackoff::builder()
                .retry_bounds(Duration::from_millis(1), Duration::from_millis(10)),
            max_retries: 2,
        });

        let resp = client.get(&url).send().await.unwrap();
        assert_eq!(resp.status().as_u16(), 200);
        assert_eq!(resp.text().await.unwrap(), "ok");
        assert_eq!(attempts.load(Ordering::SeqCst), 3);
        server.await.unwrap();
    }

    async fn assert_attempts(config: RetryConfig, status: u16, expected_attempts: usize) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let attempts = Arc::new(AtomicUsize::new(0));
        let server_attempts = attempts.clone();
        let server = tokio::spawn(async move {
            for _ in 0..expected_attempts {
                let (mut socket, _) = listener.accept().await.unwrap();
                server_attempts.fetch_add(1, Ordering::SeqCst);
                let mut reader = BufReader::new(&mut socket);
                let mut line = String::new();
                loop {
                    line.clear();
                    assert!(reader.read_line(&mut line).await.unwrap() > 0);
                    if line == "\r\n" {
                        break;
                    }
                }
                socket
                    .write_all(
                        format!(
                            "HTTP/1.1 {status} Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        )
                        .as_bytes(),
                    )
                    .await
                    .unwrap();
            }
        });
        let client = build_client(config);
        let result = tokio::time::timeout(Duration::from_secs(15), async {
            let response = client.get(url).send().await.unwrap();
            server.await.unwrap();
            response
        })
        .await
        .unwrap();
        assert_eq!(result.status().as_u16(), status);
        assert_eq!(attempts.load(Ordering::SeqCst), expected_attempts);
    }

    #[tokio::test]
    async fn disabled_retries_return_first_transient_response() {
        assert_attempts(RetryConfig::Disabled, 503, 1).await;
    }

    #[tokio::test]
    async fn default_retries_stop_after_four_attempts() {
        assert_attempts(RetryConfig::Default, 503, 4).await;
    }

    #[tokio::test]
    async fn custom_retry_limit_and_non_transient_responses_are_respected() {
        for (max_retries, status, expected_attempts) in [(1, 503, 2), (0, 503, 1), (3, 404, 1)] {
            assert_attempts(
                RetryConfig::Custom {
                    builder: ExponentialBackoff::builder()
                        .retry_bounds(Duration::from_millis(1), Duration::from_millis(10)),
                    max_retries,
                },
                status,
                expected_attempts,
            )
            .await;
        }
    }

    #[tokio::test]
    async fn retry_transient_with_retries_transient_only() {
        let policy = ExponentialBackoff::builder()
            .retry_bounds(Duration::from_millis(1), Duration::from_millis(10))
            .build_with_max_retries(2);

        let attempts = Arc::new(AtomicUsize::new(0));
        let ok = retry_transient_with(&policy, || {
            let count = attempts.fetch_add(1, Ordering::SeqCst);
            async move {
                if count < 2 {
                    Err(TransientError::Transient("stream drop"))
                } else {
                    Ok("complete")
                }
            }
        })
        .await;
        assert_eq!(ok.unwrap(), "complete");
        assert_eq!(attempts.load(Ordering::SeqCst), 3);

        let perm_attempts = Arc::new(AtomicUsize::new(0));
        let err: Result<(), &str> = retry_transient_with(&policy, || {
            perm_attempts.fetch_add(1, Ordering::SeqCst);
            async move { Err(TransientError::Permanent("404")) }
        })
        .await;
        assert_eq!(err.unwrap_err(), "404");
        assert_eq!(perm_attempts.load(Ordering::SeqCst), 1);
    }
}
