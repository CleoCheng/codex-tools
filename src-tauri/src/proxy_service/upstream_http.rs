use reqwest::{Client, Request, Response};
use std::collections::HashMap;
use std::error::Error;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

const MAX_ACCOUNT_HTTP_CLIENTS: usize = 64;

#[derive(Clone)]
struct AccountHttpPoolEntry {
    client: Client,
    last_used: Arc<AtomicU64>,
}

#[derive(Clone)]
pub(super) struct UpstreamHttp {
    default: Arc<RwLock<Client>>,
    by_account: Arc<RwLock<HashMap<String, AccountHttpPoolEntry>>>,
    access_seq: Arc<AtomicU64>,
    isolate_per_account: bool,
    builder: Arc<dyn Fn() -> reqwest::Result<Client> + Send + Sync>,
}

impl From<Client> for UpstreamHttp {
    fn from(client: Client) -> Self {
        Self {
            default: Arc::new(RwLock::new(client)),
            by_account: Arc::new(RwLock::new(HashMap::new())),
            access_seq: Arc::new(AtomicU64::new(0)),
            isolate_per_account: false,
            builder: Arc::new(Self::build_client),
        }
    }
}

impl UpstreamHttp {
    pub(super) fn new() -> Result<Self, String> {
        Self::new_isolated_with_builder(Self::build_client).map_err(describe)
    }

    fn new_isolated_with_builder(
        builder: impl Fn() -> reqwest::Result<Client> + Send + Sync + 'static,
    ) -> reqwest::Result<Self> {
        let default_client = builder()?;
        Ok(Self {
            default: Arc::new(RwLock::new(default_client)),
            by_account: Arc::new(RwLock::new(HashMap::new())),
            access_seq: Arc::new(AtomicU64::new(0)),
            isolate_per_account: true,
            builder: Arc::new(builder),
        })
    }

    fn build_client() -> reqwest::Result<Client> {
        let identity = super::client_identity::snapshot();
        Client::builder()
            .user_agent(identity.user_agent.as_str())
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(
                super::DEFAULT_PROXY_UPSTREAM_TIMEOUT_SECS,
            ))
            .build()
    }

    pub(super) fn client(&self) -> Client {
        self.default
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// 为每个 ChatGPT 账号分配独立 `reqwest::Client`（独立 TCP/TLS/HTTP2 连接池）：
    /// 同账号内保持 Keep-Alive/HTTP2 复用，不同账号绝不共享同一条 TCP/HTTP2 隧道。
    pub(super) fn client_for_account(&self, account_key: Option<&str>) -> Client {
        if !self.isolate_per_account {
            return self.client();
        }
        let Some(key) = account_key.map(str::trim).filter(|k| !k.is_empty()) else {
            return self.client();
        };
        let seq = self.access_seq.fetch_add(1, Ordering::Relaxed) + 1;
        {
            let map = self
                .by_account
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(entry) = map.get(key) {
                entry.last_used.store(seq, Ordering::Relaxed);
                return entry.client.clone();
            }
        }
        let Ok(fresh) = (self.builder)() else {
            return self.client();
        };
        let mut map = self
            .by_account
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(entry) = map.get(key) {
            entry.last_used.store(seq, Ordering::Relaxed);
            return entry.client.clone();
        }
        if map.len() >= MAX_ACCOUNT_HTTP_CLIENTS {
            if let Some(oldest_key) = map
                .iter()
                .min_by_key(|(_, entry)| entry.last_used.load(Ordering::Relaxed))
                .map(|(k, _)| k.clone())
            {
                map.remove(&oldest_key);
            }
        }
        map.insert(
            key.to_string(),
            AccountHttpPoolEntry {
                client: fresh.clone(),
                last_used: Arc::new(AtomicU64::new(seq)),
            },
        );
        fresh
    }

    fn replace_client_for_account(&self, account_key: Option<&str>, fresh: Client) {
        if self.isolate_per_account {
            if let Some(key) = account_key.map(str::trim).filter(|k| !k.is_empty()) {
                let seq = self.access_seq.fetch_add(1, Ordering::Relaxed) + 1;
                let mut map = self
                    .by_account
                    .write()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                map.insert(
                    key.to_string(),
                    AccountHttpPoolEntry {
                        client: fresh,
                        last_used: Arc::new(AtomicU64::new(seq)),
                    },
                );
                return;
            }
        }
        *self
            .default
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = fresh;
    }

    pub(super) async fn send(&self, request: Request) -> Result<Response, String> {
        self.send_for_account(None, request).await
    }

    pub(super) async fn send_for_account(
        &self,
        account_key: Option<&str>,
        request: Request,
    ) -> Result<Response, String> {
        let builder = self.builder.clone();
        self.send_with_account(account_key, request, move || (builder)())
            .await
            .map_err(describe)
    }

    #[cfg(test)]
    async fn send_with(
        &self,
        request: Request,
        reconnect: impl FnOnce() -> reqwest::Result<Client>,
    ) -> reqwest::Result<Response> {
        self.send_with_account(None, request, reconnect).await
    }

    async fn send_with_account(
        &self,
        account_key: Option<&str>,
        request: Request,
        reconnect: impl FnOnce() -> reqwest::Result<Client>,
    ) -> reqwest::Result<Response> {
        // All upstream bodies are buffered JSON. A connect failure occurs before submission.
        let first = request.try_clone().expect("buffered upstream request");
        match self.client_for_account(account_key).execute(first).await {
            Err(error) if error.is_connect() => {
                let fresh = reconnect()?;
                self.replace_client_for_account(account_key, fresh.clone());
                fresh.execute(request).await
            }
            Err(error) if error.is_request() => {
                // The server may have received this POST. Renew the pool for the next request.
                if let Ok(fresh) = reconnect() {
                    self.replace_client_for_account(account_key, fresh);
                }
                Err(error)
            }
            result => result,
        }
    }
}

fn describe(error: reqwest::Error) -> String {
    let error = error.without_url();
    let mut message = error.to_string();
    let mut cause = error.source();
    while let Some(source) = cause {
        message.push_str(": ");
        message.push_str(&source.to_string());
        cause = source.source();
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{routing::post, Router};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn refused_connection_rebuilds_and_reuses_client() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/responses", listener.local_addr().unwrap());
        let server = tokio::spawn(async {
            axum::serve(
                listener,
                Router::new().route("/responses", post(|| async { "ok" })),
            )
            .await
            .unwrap()
        });
        let unused = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy =
            reqwest::Proxy::all(format!("http://{}", unused.local_addr().unwrap())).unwrap();
        drop(unused);
        let http = UpstreamHttp::from(Client::builder().proxy(proxy).build().unwrap());
        let request = || http.client().post(&url).body("test").build().unwrap();
        let response = http
            .send_with(request(), || Client::builder().no_proxy().build())
            .await
            .unwrap();
        assert_eq!(response.text().await.unwrap(), "ok");
        assert!(http
            .send_with(request(), || panic!("client was not retained"))
            .await
            .unwrap()
            .status()
            .is_success());
        server.abort();
    }

    #[tokio::test]
    async fn isolated_upstream_http_uses_separate_clients_per_account_and_reuses_same_account() {
        let builds = Arc::new(AtomicU64::new(0));
        let builds_ref = builds.clone();
        let http = UpstreamHttp::new_isolated_with_builder(move || {
            builds_ref.fetch_add(1, Ordering::SeqCst);
            Client::builder().no_proxy().build()
        })
        .unwrap();
        assert_eq!(builds.load(Ordering::SeqCst), 1);

        let _a1 = http.client_for_account(Some("acct-a@example.com|a"));
        let _a2 = http.client_for_account(Some("acct-a@example.com|a"));
        assert_eq!(
            builds.load(Ordering::SeqCst),
            2,
            "same account should reuse its isolated HTTP client pool"
        );

        let _b1 = http.client_for_account(Some("acct-b@example.com|b"));
        assert_eq!(
            builds.load(Ordering::SeqCst),
            3,
            "different account must receive a distinct isolated HTTP client pool"
        );

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/responses", listener.local_addr().unwrap());
        let server = tokio::spawn(async {
            axum::serve(
                listener,
                Router::new().route("/responses", post(|| async { "ok" })),
            )
            .await
            .unwrap();
        });
        let req_a = http
            .client_for_account(Some("acct-a@example.com|a"))
            .post(&url)
            .body("hello")
            .build()
            .unwrap();
        let resp_a = http
            .send_for_account(Some("acct-a@example.com|a"), req_a)
            .await
            .unwrap();
        assert!(resp_a.status().is_success());
        server.abort();
    }
}
