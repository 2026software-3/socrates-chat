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
#[doc(hidden)]
pub const DISCOVERY_COOLDOWN: Duration = Duration::from_secs(5);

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

    #[doc(hidden)]
    pub fn with_test_issuer(
        mut self,
        issuer_url: &str,
        cooldown: Duration,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        self.issuer = IssuerUrl::new(issuer_url.to_string())?;
        self.http = OidcHttp(reqwest::ClientBuilder::new().no_proxy().build()?);
        self.cooldown = cooldown;
        Ok(self)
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
