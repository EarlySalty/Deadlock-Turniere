use turnier_match::steam_bridge::ActiveTaskFilter;
use turnier_match::{BridgeError, SteamBridge};

#[tokio::test]
async fn test_only_task_is_rejected_by_production_library() {
    let pool = sqlx::postgres::PgPoolOptions::new().connect_lazy_with(
        sqlx::postgres::PgConnectOptions::new()
            .host("127.0.0.1")
            .port(1),
    );
    pool.close().await;
    let bridge = SteamBridge::from_pool(pool);
    assert!(matches!(
        bridge.create_task("GC_TEST", &serde_json::json!({})).await,
        Err(BridgeError::InvalidArg(_))
    ));
    assert!(matches!(
        bridge
            .has_active_task(&ActiveTaskFilter::new("GC_TEST"))
            .await,
        Err(BridgeError::InvalidArg(_))
    ));
}
