//! Zweistufiger Rang-Cache: prozesslokales L1 (HashMap) + persistentes L2
//! (Tabelle `turnier.rank_cache`).
//!
//! Portiert `_get_memory_cache`/`_set_memory_cache`/`_get_cached_rank_profile`/
//! `_store_cached_rank_profile` aus `rank_reader.py`. TTL ist 24 h.
//!
//! Gegenüber dem Original:
//! - Der TTL-Filter liegt direkt im SELECT (`cached_at + 86400 > unixepoch()`),
//!   das spart das separate DELETE-on-expire (zweiter Roundtrip im Python). Eine
//!   abgelaufene Zeile bleibt liegen und wird beim nächsten UPSERT überschrieben;
//!   funktional identisch zum Original (abgelaufen ⇒ Cache-Miss).
//! - Pro Aufruf wird genau eine Connection aus dem geteilten Pool verwendet statt
//!   bis zu drei frischer Verbindungen.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use sqlx::FromRow;
use turnier_core::{parse_discord_id, RankProfile};
use turnier_db::Pool;

use crate::error::SteamResult;

/// Cache-TTL: 24 Stunden (entspricht `RANK_CACHE_TTL_SECONDS`).
pub const RANK_CACHE_TTL_SECONDS: i64 = 60 * 60 * 24;

/// Eine Zeile aus `turnier.rank_cache` (Spalten 1:1 zum Schema).
#[derive(Debug, FromRow)]
struct RankCacheRow {
    source: String,
    steam_id: Option<String>,
    rank: Option<String>,
    rank_tier: Option<i64>,
    subrank: Option<i64>,
    rank_score: Option<i64>,
}

impl RankCacheRow {
    fn into_profile(self) -> RankProfile {
        RankProfile {
            steam_id: self.steam_id,
            rank: self.rank,
            rank_tier: self.rank_tier,
            subrank: self.subrank,
            // Defensiv: `rank_score` ist nullable in der Tabelle; eine fehlende
            // Spalte wird als 0 gelesen (Python liefert hier `None`/0 ebenso roh).
            rank_score: self.rank_score.unwrap_or(0),
            source: self.source,
        }
    }
}

#[derive(Debug, FromRow)]
struct TimedRankCacheRow {
    remaining_secs: f64,
    #[sqlx(flatten)]
    row: RankCacheRow,
}

#[derive(Debug, FromRow)]
struct BatchRankCacheRow {
    discord_id: i64,
    fresh: bool,
    remaining_secs: f64,
    #[sqlx(flatten)]
    row: RankCacheRow,
}

#[derive(Debug, Clone)]
pub struct CachedRank {
    pub profile: RankProfile,
    pub fresh: bool,
}

/// L1-Eintrag: Ablaufzeitpunkt + gecachtes Profil.
struct MemoryEntry {
    expires_at: Instant,
    profile: RankProfile,
}

/// Zweistufiger Rang-Cache über dem geteilten App-DB-Pool.
pub struct RankCache {
    pool: Pool,
    memory: Mutex<HashMap<String, MemoryEntry>>,
    ttl: Duration,
}

impl RankCache {
    /// Erstellt den Cache über dem App-DB-Pool (`turnier.rank_cache`-Tabelle).
    pub fn new(pool: Pool) -> Self {
        Self::with_ttl(pool, RANK_CACHE_TTL_SECONDS as u64)
    }

    pub fn with_ttl(pool: Pool, seconds: u64) -> Self {
        Self {
            pool,
            memory: Mutex::new(HashMap::new()),
            ttl: Duration::from_secs(seconds),
        }
    }

    /// Liest ein noch gültiges Profil: erst L1, dann L2 (mit TTL-Filter im SELECT).
    /// Ein L2-Treffer füllt L1 nach. Gibt `None` bei Miss oder abgelaufenem Eintrag.
    pub async fn get(&self, discord_id: &str) -> SteamResult<Option<RankProfile>> {
        if let Some(profile) = self.get_memory(discord_id) {
            return Ok(Some(profile));
        }
        let discord_id_db = parse_discord_id(discord_id)?;

        let row: Option<TimedRankCacheRow> = sqlx::query_as(
            "SELECT source, steam_id, rank, rank_tier, subrank, rank_score, \
             EXTRACT(EPOCH FROM (cached_at + ($2::bigint * interval '1 second') - now()))::double precision AS remaining_secs \
             FROM turnier.\"rank_cache\" \
             WHERE discord_id = $1 AND cached_at > now() - ($2::bigint * interval '1 second')",
        )
        .bind(discord_id_db)
        .bind(self.ttl.as_secs() as i64)
        .fetch_optional(&self.pool)
        .await?;

        let Some(row) = row else {
            return Ok(None);
        };

        let remaining = self.remaining_ttl(row.remaining_secs);
        let profile = row.row.into_profile();
        if let Some(ttl) = remaining {
            self.set_memory_with_ttl(discord_id, &profile, ttl);
        }
        Ok(Some(profile))
    }

    pub async fn lookup_many(
        &self,
        discord_ids: &[String],
    ) -> SteamResult<HashMap<String, CachedRank>> {
        self.lookup_many_with_memory(discord_ids, true).await
    }

    pub async fn lookup_many_l2(
        &self,
        discord_ids: &[String],
    ) -> SteamResult<HashMap<String, CachedRank>> {
        self.lookup_many_with_memory(discord_ids, false).await
    }

    async fn lookup_many_with_memory(
        &self,
        discord_ids: &[String],
        use_memory: bool,
    ) -> SteamResult<HashMap<String, CachedRank>> {
        let mut found = HashMap::new();
        let mut pending: Vec<i64> = Vec::new();
        for discord_id in discord_ids {
            if found.contains_key(discord_id) {
                continue;
            }
            if use_memory {
                if let Some(profile) = self.get_memory(discord_id) {
                    found.insert(
                        discord_id.clone(),
                        CachedRank {
                            profile,
                            fresh: true,
                        },
                    );
                    continue;
                }
            }
            if let Ok(parsed) = parse_discord_id(discord_id) {
                pending.push(parsed);
            }
        }
        if pending.is_empty() {
            return Ok(found);
        }

        let rows: Vec<BatchRankCacheRow> = sqlx::query_as(
            "SELECT discord_id, source, steam_id, rank, rank_tier, subrank, rank_score, \
             cached_at > now() - ($2::bigint * interval '1 second') AS fresh, \
             EXTRACT(EPOCH FROM (cached_at + ($2::bigint * interval '1 second') - now()))::double precision AS remaining_secs \
             FROM turnier.\"rank_cache\" WHERE discord_id = ANY($1)",
        )
        .bind(&pending)
        .bind(self.ttl.as_secs() as i64)
        .fetch_all(&self.pool)
        .await?;

        for row in rows {
            let discord_id = row.discord_id.to_string();
            let remaining = row
                .fresh
                .then(|| self.remaining_ttl(row.remaining_secs))
                .flatten();
            let profile = row.row.into_profile();
            if let Some(ttl) = remaining {
                self.set_memory_with_ttl(&discord_id, &profile, ttl);
            } else {
                self.evict_memory(&discord_id);
            }
            found.insert(
                discord_id,
                CachedRank {
                    profile,
                    fresh: remaining.is_some(),
                },
            );
        }
        Ok(found)
    }

    /// Persistiert ein Profil per UPSERT in `turnier.rank_cache` und füllt L1.
    ///
    /// `cached_at` wird auf die DB-Uhr gesetzt. `source` fällt auf `"unknown"`
    /// zurück, falls leer.
    pub async fn store(&self, discord_id: &str, profile: &RankProfile) -> SteamResult<()> {
        let discord_id_db = parse_discord_id(discord_id)?;
        let source = if profile.source.is_empty() {
            "unknown"
        } else {
            profile.source.as_str()
        };

        sqlx::query(
            "INSERT INTO turnier.\"rank_cache\" \
             (discord_id, source, steam_id, rank, rank_tier, subrank, rank_score, cached_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, now()) \
             ON CONFLICT (discord_id) DO UPDATE SET \
             source = EXCLUDED.source, \
             steam_id = EXCLUDED.steam_id, \
             rank = EXCLUDED.rank, \
             rank_tier = EXCLUDED.rank_tier, \
             subrank = EXCLUDED.subrank, \
             rank_score = EXCLUDED.rank_score, \
             cached_at = EXCLUDED.cached_at",
        )
        .bind(discord_id_db)
        .bind(source)
        .bind(&profile.steam_id)
        .bind(&profile.rank)
        .bind(profile.rank_tier)
        .bind(profile.subrank)
        .bind(profile.rank_score)
        .execute(&self.pool)
        .await?;

        self.set_memory(discord_id, profile);
        Ok(())
    }

    /// L1-Lookup mit Lazy-Expiry (abgelaufene Einträge werden entfernt).
    fn get_memory(&self, discord_id: &str) -> Option<RankProfile> {
        let mut guard = self.memory.lock().ok()?;
        let entry = guard.get(discord_id)?;
        if entry.expires_at <= Instant::now() {
            guard.remove(discord_id);
            return None;
        }
        Some(entry.profile.clone())
    }

    fn remaining_ttl(&self, seconds: f64) -> Option<Duration> {
        clamp_remaining_ttl(seconds, self.ttl)
    }

    fn evict_memory(&self, discord_id: &str) {
        if let Ok(mut guard) = self.memory.lock() {
            guard.remove(discord_id);
        }
    }

    fn set_memory(&self, discord_id: &str, profile: &RankProfile) {
        self.set_memory_with_ttl(discord_id, profile, self.ttl);
    }

    fn set_memory_with_ttl(&self, discord_id: &str, profile: &RankProfile, ttl: Duration) {
        if let Ok(mut guard) = self.memory.lock() {
            guard.insert(
                discord_id.to_string(),
                MemoryEntry {
                    expires_at: Instant::now() + ttl.min(self.ttl),
                    profile: profile.clone(),
                },
            );
        }
    }
}

fn clamp_remaining_ttl(seconds: f64, max_ttl: Duration) -> Option<Duration> {
    if !seconds.is_finite() || seconds <= 0.0 {
        return None;
    }
    Duration::try_from_secs_f64(seconds)
        .ok()
        .map(|duration| duration.min(max_ttl))
        .filter(|duration| !duration.is_zero())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_remaining_ttl_caps_and_rejects_expired_values() {
        let max_ttl = Duration::from_secs(3600);
        assert_eq!(
            clamp_remaining_ttl(120.5, max_ttl),
            Some(Duration::from_secs_f64(120.5))
        );
        assert_eq!(clamp_remaining_ttl(7200.0, max_ttl), Some(max_ttl));
        assert_eq!(clamp_remaining_ttl(0.0, max_ttl), None);
        assert_eq!(clamp_remaining_ttl(-5.0, max_ttl), None);
        assert_eq!(clamp_remaining_ttl(f64::NAN, max_ttl), None);
        assert_eq!(clamp_remaining_ttl(f64::INFINITY, max_ttl), None);
    }
}
