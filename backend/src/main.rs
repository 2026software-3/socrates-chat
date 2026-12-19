#![warn(clippy::print_stdout, clippy::print_stderr, clippy::unwrap_used)]

use std::{num::NonZeroU32, process::ExitCode, sync::Arc, time::Duration};

use socrates_chat_backend::{
    AppState, ai::SystemAiUnavailable, ai::job_store, app, auth::identity::GoogleIdentity,
    auth::password, auth::store as auth_store, catalog, complaints, config::Config, demo, error,
    healthcheck, observability::logging, observability::service_monitor,
    radar::store as radar_store, startup_retry, summary, summary::translation,
};

#[tokio::main]
async fn main() -> ExitCode {
    // 容器健康檢查（compose 的 healthcheck 呼叫）。放在日誌初始化之前，只回傳退出碼。
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        let listen = std::env::var("LISTEN_ADDR").ok();
        let target = healthcheck::target_from_listen_addr(listen.as_deref());
        return if healthcheck::probe(target).await {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    logging::init_from_env().expect("invalid logging configuration");
    logging::install_panic_hook();

    let config = Config::from_env().expect("invalid configuration");
    let retired = socrates_chat_backend::config::retired_key_variables(|name| {
        std::env::var(name).is_ok_and(|v| !v.is_empty())
    });
    if !retired.is_empty() {
        tracing::warn!(
            variables = ?retired,
            "host API key settings are no longer used; manage AI keys in the admin and teacher UI"
        );
    }
    let retired_ai = socrates_chat_backend::config::retired_host_ai_variables(|name| {
        std::env::var(name).is_ok_and(|v| !v.is_empty())
    });
    if !retired_ai.is_empty() {
        tracing::warn!(
            variables = ?retired_ai,
            "host system AI model env settings are no longer used; manage system AI in the admin UI"
        );
    }
    // 主機重開機時網路或 DNS 可能還沒就緒：有上限地重試，超過預算才以錯誤結束（見 startup_retry）。
    let pool = match startup_retry::connect_database(
        &config.database_url,
        config.database_max_connections,
    )
    .await
    {
        Ok(pool) => pool,
        Err(class) => {
            tracing::error!(class = %class, "giving up: database unavailable at startup");
            return ExitCode::FAILURE;
        }
    };
    if std::env::var("RUN_MIGRATIONS").is_ok_and(|v| v == "true")
        && let Err(class) = startup_retry::run_migrations(&pool).await
    {
        tracing::error!(class = %class, "giving up: migrations failed at startup");
        return ExitCode::FAILURE;
    }
    match summary::recover_orphaned(&pool).await {
        Ok(0) => {}
        Ok(n) => tracing::warn!(count = n, "marked orphaned summaries as failed"),
        Err(e) => {
            tracing::error!(class = %error::db_error_class(&e), "failed to recover orphaned summaries")
        }
    }
    if socrates_chat_backend::books::recommendations::recover_orphaned(&pool)
        .await
        .is_err()
    {
        tracing::error!("failed to recover orphaned book recommendations");
    }
    // 重啟前卡住的雷達圖計算同樣標記為失敗；還在時限內的留給可能仍在執行的實例
    match radar_store::recover_orphaned(&pool, config.generation_stale_secs()).await {
        Ok(0) => {}
        Ok(n) => tracing::warn!(count = n, "marked orphaned radar results as failed"),
        Err(e) => {
            tracing::error!(class = %error::db_error_class(&e), "failed to recover orphaned radar results")
        }
    }
    match job_store::recover_orphaned(&pool, config.generation_stale_secs()).await {
        Ok(0) => {}
        Ok(n) => tracing::warn!(count = n, "marked orphaned AI jobs as failed"),
        Err(e) => {
            tracing::error!(class = %error::db_error_class(&e), "failed to recover orphaned AI jobs")
        }
    }
    if let Err(e) = catalog::seed_builtin_topics(&pool).await {
        tracing::error!(class = %error::db_error_class(&e), "failed to seed built-in topics");
    }
    if let Some(initial) = &config.admin_initial_password {
        let hash = password::hash(initial).expect("failed to hash ADMIN_INITIAL_PASSWORD");
        match auth_store::bootstrap_admins(&pool, &config.admin_emails, &hash).await {
            Ok(n) => tracing::info!(created = n, "bootstrapped admin accounts"),
            Err(e) => {
                tracing::error!(class = %error::db_error_class(&e), "failed to bootstrap admin accounts")
            }
        }
    }
    if config.demo_mode {
        match demo::seed_accounts(&pool).await {
            Ok(()) => tracing::warn!("DEMO_MODE is on: public demo accounts are active"),
            Err(e) => {
                tracing::error!(class = %error::db_error_class(&e), "failed to seed demo accounts")
            }
        }
    }
    let identity = GoogleIdentity::new(
        &config.google_client_id,
        &config.google_client_secret,
        &config.google_redirect_url,
    )
    .expect("invalid Google OIDC settings");

    let addr = config.listen_addr.clone();
    let ai = SystemAiUnavailable::new(&config.openai_model);
    let mut state = AppState::new(pool, config, Arc::new(identity), Arc::new(ai));
    if let Some(engine) = socrates_chat_backend::voice::orchestrator::VoiceEngine::from_config(
        &state.config.voice_direct,
        &state.pool,
        &state.voice_service_nodes,
    )
    .expect("invalid voice orchestrator configuration")
    {
        state = state.with_voice_engine(engine);
    }
    state.spawn_housekeeping();
    socrates_chat_backend::catalog::topic_translations::spawn_worker(&state);
    service_monitor::spawn(&state);
    match complaints::requeue_stale(&state).await {
        0 => {}
        n => tracing::warn!(count = n, "requeued stale complaint mails"),
    }
    match socrates_chat_backend::announcements::resume_pending_translations(&state).await {
        0 => {}
        n => tracing::info!(count = n, "rescheduled pending announcement translations"),
    }
    if let Ok(seconds) = std::env::var("SUMMARY_TRANSLATION_RETRY_SECS")
        && !seconds.trim().is_empty()
    {
        let seconds: NonZeroU32 = seconds
            .trim()
            .parse()
            .expect("invalid SUMMARY_TRANSLATION_RETRY_SECS");
        translation::spawn_worker(state.clone(), Duration::from_secs(u64::from(seconds.get())));
    }
    socrates_chat_backend::catalog::topic_dimensions::spawn(
        &state,
        catalog::TROLLEY_TOPIC_ID,
        "zh-TW",
    );
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .expect("failed to bind listener");
    tracing::info!("listening on {addr}");

    if let Some(internal) = state.config.internal_listen_addr {
        let listener = tokio::net::TcpListener::bind(internal)
            .await
            .expect("failed to bind internal listener");
        tracing::info!("internal listener on {internal}");
        let router = socrates_chat_backend::internal_app(state.clone());
        tokio::spawn(async move {
            if axum::serve(listener, router).await.is_err() {
                tracing::error!("internal listener stopped");
            }
        });
    }
    socrates_chat_backend::voice::nodes::spawn(&state);
    socrates_chat_backend::voice::service_nodes::spawn(&state);

    // ConnectInfo 提供 TCP 對端位址，登入的 IP 限流要用
    axum::serve(
        listener,
        app(state).into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .await
    .expect("server error");
    ExitCode::SUCCESS
}
