use super::{RetryBuilder, RetryConfig, DEFAULT_MAX_RETRIES};
use crate::ops::http::{retry_transient_with, TransientError};
use reqwest::Client;
use reqwest_middleware::{ClientBuilder, ClientWithMiddleware};
use reqwest_retry::policies::ExponentialBackoff;
use std::future::Future;

/// HTTP client paired with its retry policy so requests and body-streaming
/// operations share one retry budget via [`RetryClient::retry_transient`].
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
    /// configure the retry policy for [`Self::retry_transient`].
    pub fn from_client(client: Client, retries: RetryConfig) -> Self {
        let client = ClientBuilder::new(client).build();
        let policy = match retries {
            RetryConfig::Disabled => None,
            RetryConfig::Default => {
                Some(ExponentialBackoff::builder().build_with_max_retries(DEFAULT_MAX_RETRIES))
            }
            RetryConfig::Custom {
                builder,
                max_retries,
            } => Some(builder.build_with_max_retries(max_retries)),
        };
        Self { client, policy }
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
    async fn inner_client_does_not_apply_retry_middleware() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let attempts = Arc::new(AtomicUsize::new(0));
        let server_attempts = attempts.clone();

        let server = tokio::spawn(async move {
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
                    b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await
                .unwrap();
        });

        let client = RetryClient::builder()
            .with_retry_bounds(Duration::from_millis(1), Duration::from_millis(10))
            .with_max_retries(2)
            .build();

        let response = client.inner().get(&url).send().await.unwrap();
        assert_eq!(response.status().as_u16(), 503);
        assert_eq!(attempts.load(Ordering::SeqCst), 1);
        server.await.unwrap();
    }
}
