//! `turnier-bot`: Composition-Root und Binary des Turnier-Backends.
//!
//! Verdrahtet die Crates zu einem laufenden Dienst: Config laden → Pool öffnen →
//! [`AppState`] bauen → Scheduler-Loop starten → axum servieren. Mit `--check`
//! bootet der Prozess bis AppState/Scheduler/Router, serviert aber nicht und
//! startet keine Scheduler-Checks, für CI/Smoke-Tests.

use std::sync::Arc;

use anyhow::Context;
use turnier_api::{
    build_router,
    internal_scrims::{spawn_scrim_operational_worker, spawn_substitute_sweep_worker},
    scrim_lobby::spawn_scrim_lobby_worker,
    AppState,
};
use turnier_config::{Config, ConfigArgs, ConfigMode, CONFIG_ANCHOR};
use turnier_discord::{BrokerClient, DiscordNotifier};
use turnier_scheduler::{start_scheduler, Scheduler};

const REQUIRED_CENTRAL_DRAFT_MIGRATIONS: [i64; 3] =
    [2_026_071_610, 20_261_202_160_000, 20_261_202_170_000];

fn missing_required_draft_migrations(applied: &[i64]) -> Vec<i64> {
    REQUIRED_CENTRAL_DRAFT_MIGRATIONS
        .into_iter()
        .filter(|version| !applied.contains(version))
        .collect()
}

async fn verify_central_draft_schema(pool: &turnier_db::Pool) -> anyhow::Result<()> {
    let applied = turnier_db::sqlx::query_scalar::<_, i64>(
        "SELECT version FROM _sqlx_migrations WHERE success AND version = ANY($1)",
    )
    .bind(REQUIRED_CENTRAL_DRAFT_MIGRATIONS.as_slice())
    .fetch_all(pool)
    .await
    .context("zentrale Draft-Migrationshistorie lesen")?;
    let missing = missing_required_draft_migrations(&applied);
    if !missing.is_empty() {
        anyhow::bail!(
            "zentrales Draft-Schema ist veraltet; fehlende Deadlock-Bots-Migrationen: {missing:?}. Zuerst Deadlock-Bots/rust/target/release/dl-central-migrate ausführen"
        );
    }
    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = ConfigArgs::parse(std::env::args_os().skip(1))?;
    let parsed = Config::load_file(&args.path)?;
    match args.mode {
        ConfigMode::Validate => {
            println!(
                "{CONFIG_ANCHOR}: gültig; Neustart erforderlich; fingerprint={}",
                parsed.fingerprint()?
            );
            return Ok(());
        }
        ConfigMode::Print => {
            println!("{}", parsed.safe_status()?);
            return Ok(());
        }
        _ => {}
    }
    turnier_config::secrets::load_snapshot(&args.path).map_err(anyhow::Error::msg)?;
    init_tracing(&parsed);
    tracing::info!(anchor = CONFIG_ANCHOR, fingerprint = %parsed.fingerprint()?, "Globale TOML-Konfiguration geprüft");
    let check_only = args.mode == ConfigMode::Check;
    let config = Arc::new(parsed.with_secrets());
    if args.mode == ConfigMode::BrokerCheck {
        return check_broker_readonly(&config).await;
    }

    ensure_dirs(&config);

    // Zentrale PG-DB: DSN kommt aus DEADLOCK_CENTRAL_DSN; Wert niemals loggen.
    let pool = turnier_db::connect_central_with_config(&config.database).await?;
    verify_central_draft_schema(&pool).await?;
    tracing::info!("central DB pool opened; Draft-Schema verifiziert");

    let state = AppState::build(pool.clone(), config.clone()).await?;
    let scheduler = Scheduler::new(
        pool.clone(),
        state.match_manager.clone(),
        scheduler_notifier(&config, &pool),
        &config,
    )?;
    let app = build_router(state.clone());

    if check_only {
        tracing::info!("--check: AppState + Scheduler + Router gebaut, kein Servieren");
        return Ok(());
    }

    let addr = std::net::SocketAddr::new(
        config
            .backend_host
            .parse()
            .context("geprüfte Listener-Adresse")?,
        config.backend_port as u16,
    );
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!(%addr, "Turnier-Backend lauscht");

    // Scheduler-Loop (Phasenübergänge + Reminder) als Hintergrund-Task.
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let scheduler_handle = tokio::spawn(start_scheduler(scheduler, shutdown_rx));
    spawn_substitute_sweep_worker(state.clone());
    spawn_scrim_operational_worker(state.clone());
    spawn_scrim_lobby_worker(state.clone());
    turnier_api::captain_pick::spawn_captain_pick_worker(state.clone());
    turnier_api::observer::spawn_observer_worker(state);

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal(shutdown_tx))
    .await?;

    let _ = scheduler_handle.await;
    Ok(())
}

/// Baut den Notifier für den Scheduler (eigene Instanz, teilt Pool/Broker).
fn scheduler_notifier(config: &Config, pool: &turnier_db::Pool) -> DiscordNotifier {
    let broker = BrokerClient::from_config(config);
    DiscordNotifier::new(broker, pool.clone(), config)
}

/// Legt das Avatar-Verzeichnis an (wie `init_db` im Original).
fn ensure_dirs(config: &Config) {
    if let Err(err) = std::fs::create_dir_all(&config.avatar_dir) {
        tracing::warn!(error = %err, "Avatar-Verzeichnis konnte nicht angelegt werden");
    }
}

/// Initialisiert das Tracing-Subscriber (Env-Filter, Default `info`).
fn init_tracing(config: &Config) {
    use tracing_subscriber::{fmt, EnvFilter};
    let filter = EnvFilter::new(config.logging.level.as_str());
    fmt().with_env_filter(filter).init();
}

/// Wartet auf Ctrl-C und signalisiert dann den Shutdown an den Scheduler.
async fn shutdown_signal(shutdown_tx: tokio::sync::watch::Sender<bool>) {
    let interrupt = tokio::signal::ctrl_c();
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = interrupt => {},
        _ = terminate => {},
    }
    tracing::info!("Shutdown-Signal empfangen");
    let _ = shutdown_tx.send(true);
}

async fn check_broker_readonly(config: &Config) -> anyhow::Result<()> {
    let body: serde_json::Value = BrokerClient::from_config(config)
        .post_internal(
            turnier_discord::paths::VOICE_MEMBERS,
            &serde_json::json!({"channel_id": config.discord_sammelpunkt_channel_id}),
        )
        .await
        .map_err(|_| {
            anyhow::anyhow!("Broker-Leseprobe fehlgeschlagen; keine Antwortdetails ausgegeben")
        })?;
    if body
        .get("ok")
        .is_some_and(|value| value.as_bool() != Some(true))
    {
        anyhow::bail!("Broker-Leseprobe meldet keinen Erfolg");
    }
    let result = body.get("result").unwrap_or(&body);
    let members = result
        .get("members")
        .and_then(serde_json::Value::as_array)
        .context("Broker-Leseprobe: Mitgliederliste fehlt")?;
    if result.get("channel_id").and_then(serde_json::Value::as_i64)
        != Some(config.discord_sammelpunkt_channel_id)
        || members
            .iter()
            .any(|member| !member.is_object() || member.get("user_id").is_none())
    {
        anyhow::bail!("Broker-Leseprobe: Antwort passt nicht zum Vertrag");
    }
    println!(
        "broker-readonly-check: ok; members={}; fingerprint={}",
        members.len(),
        config.fingerprint()?
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fehlende_zentrale_draft_migration_wird_gemeldet() {
        assert_eq!(
            missing_required_draft_migrations(&[]),
            vec![2_026_071_610, 20_261_202_160_000, 20_261_202_170_000]
        );
        assert_eq!(
            missing_required_draft_migrations(&[2_026_071_610, 20_261_202_160_000]),
            vec![20_261_202_170_000]
        );
        assert_eq!(
            missing_required_draft_migrations(&[20_261_202_160_000, 20_261_202_170_000]),
            vec![2_026_071_610]
        );
        assert!(missing_required_draft_migrations(&REQUIRED_CENTRAL_DRAFT_MIGRATIONS).is_empty());
    }

    #[tokio::test]
    #[ignore = "braucht den verifizierten zentralen Scratchrestore aus tests/central-draft-schema.json"]
    async fn migrierte_zentrale_db_erfuellt_den_draft_schema_vertrag() {
        // Test-Fixture ist eine explizite lokale Peer-Verbindung. Sie benötigt
        // weder produktive Secrets noch den einmaligen Produktions-FD3.
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tests/central-draft-schema.json"))
                .expect("normale lokale Peer-Testkonfiguration");
        let value = |name| config[name].as_str().expect("Peer-Testmetadaten");
        assert!(value("database").starts_with("token_db_"));
        assert!(std::path::Path::new(value("socket")).is_absolute());
        let options = turnier_db::sqlx::postgres::PgConnectOptions::new_without_pgpass()
            .host(value("socket"))
            .port(5432)
            .username(value("user"))
            .password("")
            .database(value("database"))
            .ssl_mode(turnier_db::sqlx::postgres::PgSslMode::Disable);
        let pool = turnier_db::sqlx::postgres::PgPoolOptions::new()
            .connect_with(options)
            .await
            .expect("Wegwerf-DB verbinden");
        verify_central_draft_schema(&pool)
            .await
            .expect("zentraler Draft-Schema-Vertrag");
        pool.close().await;
    }
}
