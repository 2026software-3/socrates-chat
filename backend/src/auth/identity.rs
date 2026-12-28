use std::sync::{Arc, PoisonError, RwLock};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use futures_util::{FutureExt, future::BoxFuture};
use openidconnect::core::{CoreClient, CoreProviderMetadata, CoreResponseType};
use openidconnect::{
    AsyncHttpClient, AuthenticationFlow, AuthorizationCode, ClientId, ClientSecret, CsrfToken,
    EndpointMaybeSet, EndpointNotSet, EndpointSet, HttpClientError, HttpRequest, HttpResponse,
    IssuerUrl, Nonce, PkceCodeChallenge, PkceCodeVerifier, RedirectUrl, Scope, TokenResponse,
};
use openidconnect::{ClaimsVerificationError, DiscoveryError};

const GOOGLE_ISSUER: &str = "https://accounts.google.com";
/// discovery 與換 token 的單次請求上限；不設的話連不上時會讓登入請求一直掛著。
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// discovery 失敗後，這段時間內直接回失敗，避免排隊中的登入逐一再等一次逾時。
const DISCOVERY_COOLDOWN: Duration = Duration::from_secs(5);

/// 導向 Google 授權頁所需的資料；`state`、`nonce`、`pkce_verifier` 需暫存到資料庫。
#[derive(Debug, Clone)]
pub struct AuthRequest {
    pub url: String,
    pub state: String,
    pub nonce: String,
    pub pkce_verifier: String,
}

#[derive(Debug, Clone)]
pub struct Identity {
    pub sub: String,
    pub email: String,
    pub email_verified: bool,
    pub name: Option<String>,
}

#[derive(Debug)]
pub struct IdentityError;

#[async_trait]
pub trait IdentityProvider: Send + Sync {
    /// 供應者暫時連不上時回 `Err`，下一次呼叫會再試。
    async fn start(&self) -> Result<AuthRequest, IdentityError>;
    /// 以授權碼換 token 並驗證 ID token（簽章、iss、aud、exp、nonce）。
    async fn finish(
        &self,
        code: &str,
        nonce: &str,
        pkce_verifier: &str,
    ) -> Result<Identity, IdentityError>;
}

type GoogleClient = CoreClient<
    EndpointSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointMaybeSet,
    EndpointMaybeSet,
>;

/// openidconnect 內建的轉接只支援 reqwest 0.12，所以自行轉到本專案的 reqwest。
struct OidcHttp(reqwest::Client);

impl<'c> AsyncHttpClient<'c> for OidcHttp {
    type Error = HttpClientError<reqwest::Error>;
    type Future = BoxFuture<'c, Result<HttpResponse, Self::Error>>;

    fn call(&'c self, request: HttpRequest) -> Self::Future {
        async move {
            let request = request.try_into().map_err(Box::new)?;
            let response = self.0.execute(request).await.map_err(Box::new)?;
            let (status, headers) = (response.status(), response.headers().clone());
            let body = response.bytes().await.map_err(Box::new)?;
            let mut converted = HttpResponse::new(body.into());
            *converted.status_mut() = status;
            *converted.headers_mut() = headers;
            Ok(converted)
        }
        .boxed()
    }
}

/// Google 登入。OIDC discovery 延到第一次使用時才做，Google 暫時連不上不會擋住服務啟動；
/// Google 輪替簽章金鑰後，驗章失敗時重新抓取。
pub struct GoogleIdentity {
    issuer: IssuerUrl,
    client_id: ClientId,
    client_secret: ClientSecret,
    redirect_url: RedirectUrl,
    http: OidcHttp,
    cached: RwLock<Option<Arc<GoogleClient>>>,
    /// 同時間只讓一個 discovery 進行；值是上次失敗的時間。
    discovery: tokio::sync::Mutex<Option<Instant>>,
    cooldown: Duration,
}

impl GoogleIdentity {
    /// 只檢查本機設定，不連網路。
    pub fn new(
        client_id: &str,
        client_secret: &str,
        redirect_url: &str,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        // 不跟隨轉址，避免 SSRF
        let http = reqwest::ClientBuilder::new()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(REQUEST_TIMEOUT)
            .build()?;
        Ok(Self {
            issuer: IssuerUrl::new(GOOGLE_ISSUER.to_string())?,
            client_id: ClientId::new(client_id.to_string()),
            client_secret: ClientSecret::new(client_secret.to_string()),
            redirect_url: RedirectUrl::new(redirect_url.to_string())?,
            http: OidcHttp(http),
            cached: RwLock::default(),
            discovery: Default::default(),
            cooldown: DISCOVERY_COOLDOWN,
        })
    }

    fn cached(&self) -> Option<Arc<GoogleClient>> {
        self.cached
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    async fn client(&self) -> Result<Arc<GoogleClient>, IdentityError> {
        match self.cached() {
            Some(client) => Ok(client),
            None => self.discover(None).await,
        }
    }

    /// 重新抓 metadata 與 JWKS。`stale` 是剛才驗章失敗的那份，別的請求已經換掉時直接用新的。
    /// 失敗不快取也不清掉舊的，之後的呼叫再試。
    async fn discover(
        &self,
        stale: Option<&Arc<GoogleClient>>,
    ) -> Result<Arc<GoogleClient>, IdentityError> {
        let mut last_failure = self.discovery.lock().await;
        if let Some(current) = self.cached()
            && stale.is_none_or(|stale| !Arc::ptr_eq(&current, stale))
        {
            return Ok(current);
        }
        if last_failure.is_some_and(|at| at.elapsed() < self.cooldown) {
            return Err(IdentityError);
        }
        let metadata = CoreProviderMetadata::discover_async(self.issuer.clone(), &self.http)
            .await
            .map_err(|error| {
                *last_failure = Some(Instant::now());
                // 只記分類；上游回應內容不進日誌
                let class = match error {
                    DiscoveryError::Request(_) => "request",
                    DiscoveryError::Response(..) => "response",
                    DiscoveryError::Parse(_) => "parse",
                    DiscoveryError::Validation(_) => "validation",
                    _ => "other",
                };
                tracing::warn!(stage = "discovery", class, "google oidc discovery failed");
                IdentityError
            })?;
        let client = Arc::new(
            CoreClient::from_provider_metadata(
                metadata,
                self.client_id.clone(),
                Some(self.client_secret.clone()),
            )
            .set_redirect_uri(self.redirect_url.clone()),
        );
        *self.cached.write().unwrap_or_else(PoisonError::into_inner) = Some(client.clone());
        Ok(client)
    }
}

#[async_trait]
impl IdentityProvider for GoogleIdentity {
    async fn start(&self) -> Result<AuthRequest, IdentityError> {
        let client = self.client().await?;
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let (url, state, nonce) = client
            .authorize_url(
                AuthenticationFlow::<CoreResponseType>::AuthorizationCode,
                CsrfToken::new_random,
                Nonce::new_random,
            )
            .add_scope(Scope::new("email".to_string()))
            .add_scope(Scope::new("profile".to_string()))
            .set_pkce_challenge(challenge)
            .url();
        Ok(AuthRequest {
            url: url.to_string(),
            state: state.secret().clone(),
            nonce: nonce.secret().clone(),
            pkce_verifier: verifier.secret().clone(),
        })
    }

    async fn finish(
        &self,
        code: &str,
        nonce: &str,
        pkce_verifier: &str,
    ) -> Result<Identity, IdentityError> {
        crate::observability::telemetry::in_component_span("auth", "google_oidc_exchange", async {
            let client = self.client().await?;
            let token = client
                .exchange_code(AuthorizationCode::new(code.to_string()))
                .map_err(|_| {
                    tracing::warn!(
                        stage = "token_endpoint_missing",
                        "google oidc exchange failed"
                    );
                    IdentityError
                })?
                .set_pkce_verifier(PkceCodeVerifier::new(pkce_verifier.to_string()))
                .request_async(&self.http)
                .await
                .map_err(|_| {
                    tracing::warn!(stage = "token_exchange", "google oidc exchange failed");
                    IdentityError
                })?;
            let id_token = token.id_token().ok_or_else(|| {
                tracing::warn!(stage = "missing_id_token", "google oidc exchange failed");
                IdentityError
            })?;
            let nonce = Nonce::new(nonce.to_string());
            let verifier = client.id_token_verifier();
            let refreshed;
            let verified = match id_token.claims(&verifier, &nonce) {
                // 供應者可能換了簽章金鑰：重抓後用同一個 ID token 再驗一次（授權碼只能換一次）
                Err(error @ ClaimsVerificationError::SignatureVerification(_)) => {
                    match self.discover(Some(&client)).await {
                        Ok(client) => {
                            refreshed = client;
                            id_token.claims(&refreshed.id_token_verifier(), &nonce)
                        }
                        Err(_) => Err(error),
                    }
                }
                verified => verified,
            };
            let claims = verified.map_err(|_| {
                tracing::warn!(
                    stage = "id_token_verification",
                    "google oidc exchange failed"
                );
                IdentityError
            })?;
            let email = claims.email().map(|e| e.to_string()).ok_or_else(|| {
                tracing::warn!(stage = "missing_email", "google oidc exchange failed");
                IdentityError
            })?;
            Ok(Identity {
                sub: claims.subject().to_string(),
                email,
                email_verified: claims.email_verified().unwrap_or(false),
                name: claims
                    .name()
                    .and_then(|n| n.get(None))
                    .map(|n| n.to_string()),
            })
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io,
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, AtomicUsize, Ordering},
        },
    };

    use axum::{
        Json, Router,
        http::StatusCode,
        routing::{get, post},
    };
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    use openidconnect::core::{CoreJwsSigningAlgorithm, CoreRsaPrivateSigningKey};
    use openidconnect::{JsonWebKeyId, PrivateSigningKey};
    use serde_json::{Value, json};
    use tracing::Instrument;
    use tracing_subscriber::fmt::MakeWriter;

    use super::*;

    #[derive(Clone, Default)]
    struct Captured(Arc<Mutex<Vec<u8>>>);
    struct Sink(Arc<Mutex<Vec<u8>>>);
    impl io::Write for Sink {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl<'a> MakeWriter<'a> for Captured {
        type Writer = Sink;
        fn make_writer(&'a self) -> Sink {
            Sink(self.0.clone())
        }
    }

    #[tokio::test]
    async fn finish_runs_in_auth_component_span_and_never_logs_oauth_secrets() {
        use axum::response::IntoResponse;

        let captured = Captured::default();
        let subscriber = crate::observability::logging::json_subscriber()
            .with_env_filter(crate::observability::logging::env_filter(Some("info")))
            .with_writer(captured.clone())
            .finish();
        let _guard = tracing::subscriber::set_default(subscriber);

        let auth_code = format!("synthetic-code-{}", uuid::Uuid::new_v4());
        let nonce = format!("synthetic-nonce-{}", uuid::Uuid::new_v4());
        let pkce_verifier = format!("synthetic-verifier-{}", uuid::Uuid::new_v4());
        let client_secret = format!("synthetic-client-secret-{}", uuid::Uuid::new_v4());
        const SECRET_UPSTREAM_ERROR: &str = "SENSITIVE-UPSTREAM-OIDC-ERROR-BODY";
        let access_token = format!("synthetic-access-token-{}", uuid::Uuid::new_v4());
        const SECRET_EMAIL: &str = "secret-oidc-student@example.com";
        const SECRET_SUB: &str = "secret-oidc-subject-888";

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let fake_header = URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256","kid":"missing-key"}"#);
        let fake_claims = URL_SAFE_NO_PAD.encode(
            json!({
                "iss": format!("http://{addr}"),
                "sub": SECRET_SUB,
                "aud": "synthetic-client-id",
                "exp": 9_999_999_999u64,
                "iat": 1_700_000_000u64,
                "nonce": nonce.as_str(),
                "email": SECRET_EMAIL,
                "email_verified": true
            })
            .to_string(),
        );
        let fake_id_token = format!("{fake_header}.{fake_claims}.AAAA");
        let no_id_token = access_token.clone();
        let bad_id_access_token = access_token.clone();
        let app = Router::new()
            .route(
                "/token-error",
                post(|| async { (StatusCode::BAD_REQUEST, SECRET_UPSTREAM_ERROR) }),
            )
            .route(
                "/token-no-id",
                post(move || {
                    let access_token = no_id_token.clone();
                    async move {
                        Json(json!({
                            "access_token": access_token,
                            "token_type": "Bearer"
                        }))
                        .into_response()
                    }
                }),
            )
            .route(
                "/token-bad-id",
                post({
                    let fake_id_token = fake_id_token.clone();
                    move || {
                        let fake_id_token = fake_id_token.clone();
                        let access_token = bad_id_access_token.clone();
                        async move {
                            Json(json!({
                                "access_token": access_token,
                                "token_type": "Bearer",
                                "id_token": fake_id_token
                            }))
                            .into_response()
                        }
                    }
                }),
            );
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let build_provider = |token_path: Option<&str>| {
            let mut raw = json!({
                "issuer": format!("http://{addr}"),
                "authorization_endpoint": format!("http://{addr}/auth"),
                "jwks_uri": format!("http://{addr}/jwks"),
                "response_types_supported": ["code"],
                "subject_types_supported": ["public"],
                "id_token_signing_alg_values_supported": ["RS256"]
            });
            if let Some(path) = token_path {
                raw["token_endpoint"] = json!(format!("http://{addr}{path}"));
            }
            let metadata: CoreProviderMetadata = serde_json::from_value(raw).unwrap();
            let client = CoreClient::from_provider_metadata(
                metadata,
                ClientId::new("synthetic-client-id".to_string()),
                Some(ClientSecret::new(client_secret.clone())),
            )
            .set_redirect_uri(
                RedirectUrl::new("https://app.test/api/auth/google/callback".into()).unwrap(),
            );
            let http = reqwest::ClientBuilder::new()
                .redirect(reqwest::redirect::Policy::none())
                .no_proxy()
                .build()
                .unwrap();
            GoogleIdentity {
                issuer: IssuerUrl::new(format!("http://{addr}")).unwrap(),
                client_id: ClientId::new("synthetic-client-id".to_string()),
                client_secret: ClientSecret::new(client_secret.clone()),
                redirect_url: RedirectUrl::new("https://app.test/api/auth/google/callback".into())
                    .unwrap(),
                http: OidcHttp(http),
                cached: RwLock::new(Some(Arc::new(client))),
                discovery: Default::default(),
                cooldown: DISCOVERY_COOLDOWN,
            }
        };

        let parent_trace = crate::observability::telemetry::TraceContext::new_root();
        let expected_trace_id = parent_trace.trace_id.clone();
        let expected_parent_span = parent_trace.span_id.clone();
        let req_id = uuid::Uuid::new_v4().to_string();
        let expected_req_id = req_id.clone();
        let root_span = tracing::info_span!(
            "http_request",
            request_id = %req_id,
            trace_id = %parent_trace.trace_id,
            span_id = %parent_trace.span_id,
            method = "GET",
            route = "/api/auth/google/callback"
        );

        let providers = [
            build_provider(None),
            build_provider(Some("/token-error")),
            build_provider(Some("/token-no-id")),
            build_provider(Some("/token-bad-id")),
        ];

        crate::error::REQUEST_ID
            .scope(
                req_id,
                crate::observability::telemetry::scope_trace(
                    parent_trace,
                    async {
                        for provider in &providers {
                            assert!(
                                provider
                                    .finish(&auth_code, &nonce, &pkce_verifier)
                                    .await
                                    .is_err()
                            );
                        }
                    }
                    .instrument(root_span),
                ),
            )
            .await;

        server.abort();

        let out = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
        for (label, value) in [
            ("authorization code", auth_code.as_str()),
            ("nonce", nonce.as_str()),
            ("PKCE verifier", pkce_verifier.as_str()),
            ("client secret", client_secret.as_str()),
            ("upstream error body", SECRET_UPSTREAM_ERROR),
            ("access token", access_token.as_str()),
            ("email", SECRET_EMAIL),
            ("subject", SECRET_SUB),
            ("id_token", fake_id_token.as_str()),
        ] {
            assert!(!out.contains(value), "OIDC {label} leaked into logs");
        }

        let entries: Vec<Value> = out
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        let expected_stages = [
            "token_endpoint_missing",
            "token_exchange",
            "missing_id_token",
            "discovery",
            "id_token_verification",
        ];
        assert_eq!(entries.len(), expected_stages.len());
        for (entry, expected_stage) in entries.iter().zip(expected_stages) {
            assert_eq!(entry["level"], "WARN");
            let message = if expected_stage == "discovery" {
                "google oidc discovery failed"
            } else {
                "google oidc exchange failed"
            };
            assert_eq!(entry["fields"]["message"], message);
            assert_eq!(entry["fields"]["stage"], expected_stage);
            assert_eq!(entry["span"]["component"], "auth");
            assert_eq!(entry["span"]["operation"], "google_oidc_exchange");
            assert_eq!(entry["span"]["trace_id"], expected_trace_id);
            assert_eq!(entry["span"]["parent_span_id"], expected_parent_span);
            assert_eq!(entry["span"]["request_id"], expected_req_id);

            let spans = entry["spans"].as_array().expect("span tree");
            assert_eq!(spans.len(), 2);
            assert_eq!(spans[0]["name"], "http_request");
            assert_eq!(spans[1]["name"], "component");
            assert_eq!(spans[1]["component"], "auth");
        }
    }

    fn new_key(kid: &str) -> (String, Arc<CoreRsaPrivateSigningKey>) {
        use rsa::pkcs1::{EncodeRsaPrivateKey, LineEnding};

        let pem = rsa::RsaPrivateKey::new(&mut rsa::rand_core::OsRng, 2048)
            .unwrap()
            .to_pkcs1_pem(LineEnding::LF)
            .unwrap();
        let key =
            CoreRsaPrivateSigningKey::from_pem(&pem, Some(JsonWebKeyId::new(kid.to_string())))
                .unwrap();
        (kid.to_string(), Arc::new(key))
    }

    type Key = Arc<Mutex<Option<(String, Arc<CoreRsaPrivateSigningKey>)>>>;

    /// 本機假 issuer：`up` 為 false 時 discovery 回 503；`hits`、`token_hits` 記錄被打幾次。
    /// JWKS 公開 `published`，token 端點用 `signer` 簽 ID token。
    struct Issuer {
        url: String,
        /// 假 ID token 帶的 nonce；登入時要用同一個值。
        nonce: String,
        up: Arc<AtomicBool>,
        hits: Arc<AtomicUsize>,
        token_hits: Arc<AtomicUsize>,
        published: Key,
        signer: Key,
    }

    impl Issuer {
        fn rotate_to(&self, kid: &str) {
            let key = new_key(kid);
            *self.published.lock().unwrap() = Some(key.clone());
            *self.signer.lock().unwrap() = Some(key);
        }

        fn sign_with_unpublished(&self, kid: &str) {
            *self.signer.lock().unwrap() = Some(new_key(kid));
        }
    }

    fn id_token(issuer: &str, nonce: &str, kid: &str, key: &CoreRsaPrivateSigningKey) -> String {
        let header = json!({"alg": "RS256", "kid": kid}).to_string();
        let claims = json!({
            "iss": issuer,
            "sub": "synthetic-subject",
            "aud": "synthetic-client-id",
            "exp": 9_999_999_999u64,
            "iat": 1_700_000_000u64,
            "nonce": nonce,
            "email": "rotation@example.com",
            "email_verified": true
        })
        .to_string();
        let message = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(header),
            URL_SAFE_NO_PAD.encode(claims)
        );
        let signature = key
            .sign(
                &CoreJwsSigningAlgorithm::RsaSsaPkcs1V15Sha256,
                message.as_bytes(),
            )
            .unwrap();
        format!("{message}.{}", URL_SAFE_NO_PAD.encode(signature))
    }

    async fn fake_issuer(up: bool) -> Issuer {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let up = Arc::new(AtomicBool::new(up));
        let hits = Arc::new(AtomicUsize::new(0));
        let metadata = json!({
            "issuer": url,
            "authorization_endpoint": format!("{url}/auth"),
            "token_endpoint": format!("{url}/token"),
            "jwks_uri": format!("{url}/jwks"),
            "response_types_supported": ["code"],
            "subject_types_supported": ["public"],
            "id_token_signing_alg_values_supported": ["RS256"]
        });
        let (is_up, count) = (up.clone(), hits.clone());
        let token_hits = Arc::new(AtomicUsize::new(0));
        let published = Key::default();
        let signer = Key::default();
        let (jwks_key, token_key) = (published.clone(), signer.clone());
        let (token_count, token_issuer) = (token_hits.clone(), url.clone());
        let nonce = format!("synthetic-nonce-{}", uuid::Uuid::new_v4());
        let token_nonce = nonce.clone();
        let app = Router::new()
            .route(
                "/.well-known/openid-configuration",
                get(move || {
                    count.fetch_add(1, Ordering::SeqCst);
                    let ok = is_up.load(Ordering::SeqCst);
                    let metadata = metadata.clone();
                    async move {
                        if ok {
                            Ok(Json(metadata))
                        } else {
                            Err(StatusCode::SERVICE_UNAVAILABLE)
                        }
                    }
                }),
            )
            .route(
                "/jwks",
                get(move || {
                    let keys: Vec<_> = jwks_key
                        .lock()
                        .unwrap()
                        .iter()
                        .map(|(_, key)| key.as_verification_key())
                        .collect();
                    async move { Json(json!({"keys": keys})) }
                }),
            )
            .route(
                "/token",
                post(move || {
                    token_count.fetch_add(1, Ordering::SeqCst);
                    let (kid, key) = token_key.lock().unwrap().clone().unwrap();
                    let id_token = id_token(&token_issuer, &token_nonce, &kid, &key);
                    async move {
                        Json(json!({
                            "access_token": "synthetic-access-token",
                            "token_type": "Bearer",
                            "id_token": id_token
                        }))
                    }
                }),
            );
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Issuer {
            url,
            nonce,
            up,
            hits,
            token_hits,
            published,
            signer,
        }
    }

    fn provider(issuer: &Issuer, cooldown: Duration) -> GoogleIdentity {
        let mut provider = GoogleIdentity::new(
            "synthetic-client-id",
            "synthetic-client-secret",
            "https://app.test/api/auth/google/callback",
        )
        .unwrap();
        provider.issuer = IssuerUrl::new(issuer.url.clone()).unwrap();
        provider.http = OidcHttp(reqwest::ClientBuilder::new().no_proxy().build().unwrap());
        provider.cooldown = cooldown;
        provider
    }

    #[tokio::test]
    async fn discovery_is_not_attempted_until_first_use_and_is_then_cached() {
        let issuer = fake_issuer(true).await;
        let google = provider(&issuer, DISCOVERY_COOLDOWN);
        assert_eq!(issuer.hits.load(Ordering::SeqCst), 0);

        let first = google.start().await.unwrap();
        assert!(first.url.starts_with(&format!("{}/auth?", issuer.url)));
        google.start().await.unwrap();
        assert_eq!(issuer.hits.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn discovery_failure_is_retried_once_the_issuer_recovers() {
        let issuer = fake_issuer(false).await;
        let google = provider(&issuer, Duration::ZERO);
        assert!(google.start().await.is_err());
        assert!(finish(&google, &issuer).await.is_err());

        issuer.up.store(true, Ordering::SeqCst);
        assert!(google.start().await.is_ok());
        assert_eq!(issuer.hits.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn logins_during_the_cooldown_fail_without_calling_the_issuer_again() {
        let issuer = fake_issuer(false).await;
        let google = provider(&issuer, Duration::from_secs(3600));
        let (a, b, c) = tokio::join!(google.start(), google.start(), google.start());
        assert!(a.is_err() && b.is_err() && c.is_err());

        issuer.up.store(true, Ordering::SeqCst);
        assert!(google.start().await.is_err());
        assert_eq!(issuer.hits.load(Ordering::SeqCst), 1);
    }

    async fn finish(google: &GoogleIdentity, issuer: &Issuer) -> Result<Identity, IdentityError> {
        google
            .finish("synthetic-code", &issuer.nonce, "verifier")
            .await
    }

    #[tokio::test]
    async fn rotated_signing_keys_are_refetched_without_exchanging_the_code_again() {
        let issuer = fake_issuer(true).await;
        issuer.rotate_to("key-a");
        let google = provider(&issuer, DISCOVERY_COOLDOWN);
        finish(&google, &issuer).await.unwrap();

        issuer.rotate_to("key-b");
        let identity = finish(&google, &issuer).await.unwrap();
        assert_eq!(identity.sub, "synthetic-subject");
        assert_eq!(issuer.hits.load(Ordering::SeqCst), 2);
        assert_eq!(issuer.token_hits.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn concurrent_logins_after_a_rotation_refetch_once() {
        let issuer = fake_issuer(true).await;
        issuer.rotate_to("key-a");
        let google = provider(&issuer, DISCOVERY_COOLDOWN);
        finish(&google, &issuer).await.unwrap();

        issuer.rotate_to("key-b");
        let (a, b, c) = tokio::join!(
            finish(&google, &issuer),
            finish(&google, &issuer),
            finish(&google, &issuer)
        );
        assert!(a.is_ok() && b.is_ok() && c.is_ok());
        assert_eq!(issuer.hits.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_signature_no_published_key_matches_is_rejected_after_one_refetch() {
        let issuer = fake_issuer(true).await;
        issuer.rotate_to("key-a");
        let google = provider(&issuer, DISCOVERY_COOLDOWN);
        google.start().await.unwrap();

        issuer.sign_with_unpublished("key-x");
        assert!(finish(&google, &issuer).await.is_err());
        assert_eq!(issuer.hits.load(Ordering::SeqCst), 2);
        assert_eq!(issuer.token_hits.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_failed_refetch_keeps_the_cached_keys_and_is_retried_later() {
        let issuer = fake_issuer(true).await;
        issuer.rotate_to("key-a");
        let google = provider(&issuer, Duration::ZERO);
        finish(&google, &issuer).await.unwrap();

        issuer.rotate_to("key-b");
        issuer.up.store(false, Ordering::SeqCst);
        assert!(finish(&google, &issuer).await.is_err());
        assert!(google.start().await.is_ok());

        issuer.up.store(true, Ordering::SeqCst);
        assert!(finish(&google, &issuer).await.is_ok());
    }
}
