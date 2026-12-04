use sqlx::{Connection, PgConnection};

use turnier_db::Pool;

use crate::kind::MatchKind;

pub(crate) struct LobbyLock {
    conn: PgConnection,
}

impl LobbyLock {
    pub(crate) async fn try_acquire(
        pool: &Pool,
        kind: MatchKind,
        match_id: i64,
    ) -> sqlx::Result<Option<Self>> {
        let key = format!("turnier-lobby:{}:{match_id}", kind.as_str());
        let options = pool.connect_options();
        let mut conn = PgConnection::connect_with(&options).await?;
        let locked: bool =
            sqlx::query_scalar("SELECT pg_try_advisory_lock(hashtextextended($1, 0))")
                .bind(&key)
                .fetch_one(&mut conn)
                .await?;
        if locked {
            return Ok(Some(Self { conn }));
        }
        close(conn).await;
        Ok(None)
    }

    pub(crate) async fn release(self) {
        close(self.conn).await;
    }
}

async fn close(conn: PgConnection) {
    if let Err(err) = conn.close().await {
        tracing::warn!(error = %err, "Lobby-Sperrverbindung konnte nicht sauber geschlossen werden");
    }
}
