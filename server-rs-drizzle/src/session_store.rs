//! tower-sessions の SessionStore を drizzle-rs で実装する (Toasty 版の session_store.rs と同じ方針)。
//!
//! テーブルはアプリのスキーマ (`schema.rs` の `Sessions`) に含め、同じマイグレーション経路に載せる。
//! cookie に載る session id は DB にそのまま置かず、SHA-256 の hex を主キーにする。

use async_trait::async_trait;
use drizzle::core::expr::{and, eq, gt, lte};
use sha2::{Digest, Sha256};
use time::OffsetDateTime;
use tower_sessions::{
    ExpiredDeletion, SessionStore,
    session::{Id, Record},
    session_store::{Error, Result},
};

use crate::{
    db::Pool,
    schema::{InsertSessions, Schema, SelectSessions, UpdateSessions},
};

#[derive(Clone)]
pub struct DrizzleSessionStore {
    pool: Pool,
}

impl std::fmt::Debug for DrizzleSessionStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DrizzleSessionStore")
            .finish_non_exhaustive()
    }
}

impl DrizzleSessionStore {
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }
}

/// cookie に載る session id (i128) は DB にそのまま置かず、SHA-256 の hex を主キーにする。
fn key(id: &Id) -> String {
    hex::encode(Sha256::digest(id.to_string().as_bytes()))
}

fn backend(e: impl std::fmt::Display) -> Error {
    Error::Backend(e.to_string())
}

fn encode(record: &Record) -> Result<String> {
    serde_json::to_string(&record.data).map_err(|e| Error::Encode(e.to_string()))
}

#[async_trait]
impl SessionStore for DrizzleSessionStore {
    async fn create(&self, record: &mut Record) -> Result<()> {
        let db = self.pool.get().await.map_err(backend)?;
        let Schema { sessions, .. } = Schema::new();
        let data = encode(record)?;
        // id は 128bit 乱数なので衝突は事実上起きないが、契約上は衝突時に作り直す。
        // ON CONFLICT DO NOTHING で 0 行なら衝突。
        for _ in 0..3 {
            let inserted = db
                .insert(sessions)
                .value(InsertSessions::new(
                    key(&record.id),
                    data.clone(),
                    record.expiry_date,
                ))
                .on_conflict(sessions.id)
                .do_nothing()
                .execute()
                .await
                .map_err(backend)?;
            if inserted == 1 {
                return Ok(());
            }
            record.id = Id::default();
        }
        Err(Error::Backend("session id collision".into()))
    }

    async fn save(&self, record: &Record) -> Result<()> {
        let db = self.pool.get().await.map_err(backend)?;
        let Schema { sessions, .. } = Schema::new();
        let data = encode(record)?;
        db.insert(sessions)
            .value(InsertSessions::new(
                key(&record.id),
                data.clone(),
                record.expiry_date,
            ))
            .on_conflict(sessions.id)
            .do_update(
                UpdateSessions::default()
                    .with_data(data)
                    .with_expires_at(record.expiry_date),
            )
            .execute()
            .await
            .map_err(backend)?;
        Ok(())
    }

    async fn load(&self, id: &Id) -> Result<Option<Record>> {
        let db = self.pool.get().await.map_err(backend)?;
        let Schema { sessions, .. } = Schema::new();
        let row: Option<SelectSessions> = db
            .select(())
            .from(sessions)
            .r#where(and(
                eq(sessions.id, key(id)),
                gt(sessions.expires_at, OffsetDateTime::now_utc()),
            ))
            .get()
            .await
            .map_err(backend)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let data = serde_json::from_str(&row.data).map_err(|e| Error::Decode(e.to_string()))?;
        Ok(Some(Record {
            id: *id,
            data,
            expiry_date: row.expires_at,
        }))
    }

    async fn delete(&self, id: &Id) -> Result<()> {
        let db = self.pool.get().await.map_err(backend)?;
        let Schema { sessions, .. } = Schema::new();
        db.delete(sessions)
            .r#where(eq(sessions.id, key(id)))
            .execute()
            .await
            .map_err(backend)?;
        Ok(())
    }
}

#[async_trait]
impl ExpiredDeletion for DrizzleSessionStore {
    async fn delete_expired(&self) -> Result<()> {
        let db = self.pool.get().await.map_err(backend)?;
        let Schema { sessions, .. } = Schema::new();
        db.delete(sessions)
            .r#where(lte(sessions.expires_at, OffsetDateTime::now_utc()))
            .execute()
            .await
            .map_err(backend)?;
        Ok(())
    }
}
