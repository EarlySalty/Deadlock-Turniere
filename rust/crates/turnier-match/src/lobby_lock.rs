use sqlx::pool::PoolConnection;
use sqlx::Postgres;

use turnier_db::Pool;

use crate::kind::MatchKind;

pub(crate) struct LobbyLock {
    conn: Option<PoolConnection<Postgres>>,
    key: String,
}

impl LobbyLock {
    pub(crate) async fn try_acquire(
        pool: &Pool,
        kind: MatchKind,
        match_id: i64,
    ) -> sqlx::Result<Option<Self>> {
        let key = format!("turnier-lobby:{}:{match_id}", kind.as_str());
        let mut conn = pool.acquire().await?;
        let locked: bool =
            sqlx::query_scalar("SELECT pg_try_advisory_lock(hashtextextended($1, 0))")
                .bind(&key)
                .fetch_one(&mut *conn)
                .await?;
        Ok(locked.then(|| Self {
            conn: Some(conn),
            key,
        }))
    }

    pub(crate) async fn release(mut self) {
        let Some(mut conn) = self.conn.take() else {
            return;
        };
        let unlocked: sqlx::Result<bool> =
            sqlx::query_scalar("SELECT pg_advisory_unlock(hashtextextended($1, 0))")
                .bind(&self.key)
                .fetch_one(&mut *conn)
                .await;
        if !matches!(unlocked, Ok(true)) {
            drop(conn.detach());
        }
    }
}

impl Drop for LobbyLock {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take() {
            drop(conn.detach());
        }
    }
}
