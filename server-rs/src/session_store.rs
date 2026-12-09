//! tower-sessions の SessionStore を Toasty で実装する。
//!
//! 既製の tower-sessions-sqlx-store を使うと DB 層が sqlx と Toasty の 2 本立てになるので、
//! 同じ Db とマイグレーション経路に載せるために自前で書く (100 行程度)。

use async_trait::async_trait;
use jiff::Timestamp;
use sha2::{Digest, Sha256};
use time::OffsetDateTime;
use tower_sessions::{
    ExpiredDeletion, SessionStore,
    session::{Id, Record},
    session_store::{Error, Result},
};

use crate::models::Session;

#[derive(Clone)]
pub struct ToastySessionStore {
    db: toasty::Db,
}

impl std::fmt::Debug for ToastySessionStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToastySessionStore").finish_non_exhaustive()
    }
}

impl ToastySessionStore {
    pub fn new(db: toasty::Db) -> Self {
        Self { db }
    }
}

/// cookie に載る session id (i128) は DB にそのまま置かず、SHA-256 の hex を主キーにする。
fn key(id: &Id) -> String {
    hex::encode(Sha256::digest(id.to_string().as_bytes()))
}

fn to_ts(t: OffsetDateTime) -> Result<Timestamp> {
    Timestamp::from_nanosecond(t.unix_timestamp_nanos()).map_err(|e| Error::Encode(e.to_string()))
}

fn backend(e: impl std::fmt::Display) -> Error {
    Error::Backend(e.to_string())
}

#[async_trait]
impl SessionStore for ToastySessionStore {
    async fn create(&self, record: &mut Record) -> Result<()> {
        let mut db = self.db.clone();
        let data = serde_json::to_string(&record.data).map_err(|e| Error::Encode(e.to_string()))?;
        let expires_at = to_ts(record.expiry_date)?;
        // id は 128bit 乱数なので衝突は事実上起きないが、契約上は衝突時に作り直す。
        for _ in 0..3 {
            let k = key(&record.id);
            if Session::filter_by_id(&k).first().exec(&mut db).await.map_err(backend)?.is_none() {
                toasty::create!(Session { id: k, data: data.clone(), expires_at })
                    .exec(&mut db)
                    .await
                    .map_err(backend)?;
                return Ok(());
            }
            record.id = Id::default();
        }
        Err(Error::Backend("session id collision".into()))
    }

    async fn save(&self, record: &Record) -> Result<()> {
        let mut db = self.db.clone();
        let data = serde_json::to_string(&record.data).map_err(|e| Error::Encode(e.to_string()))?;
        Session::upsert_by_id(key(&record.id))
            .data(data)
            .expires_at(to_ts(record.expiry_date)?)
            .exec(&mut db)
            .await
            .map_err(backend)?;
        Ok(())
    }

    async fn load(&self, id: &Id) -> Result<Option<Record>> {
        let mut db = self.db.clone();
        let Some(row) = Session::filter_by_id(key(id))
            .first()
            .exec(&mut db)
            .await
            .map_err(backend)?
        else {
            return Ok(None);
        };
        if row.expires_at <= Timestamp::now() {
            return Ok(None);
        }
        let expiry_date = OffsetDateTime::from_unix_timestamp_nanos(row.expires_at.as_nanosecond())
            .map_err(|e| Error::Decode(e.to_string()))?;
        let data = serde_json::from_str(&row.data).map_err(|e| Error::Decode(e.to_string()))?;
        Ok(Some(Record { id: *id, data, expiry_date }))
    }

    async fn delete(&self, id: &Id) -> Result<()> {
        let mut db = self.db.clone();
        Session::filter_by_id(key(id))
            .delete()
            .exec(&mut db)
            .await
            .map_err(backend)?;
        Ok(())
    }
}

#[async_trait]
impl ExpiredDeletion for ToastySessionStore {
    async fn delete_expired(&self) -> Result<()> {
        let mut db = self.db.clone();
        Session::filter(Session::fields().expires_at().le(Timestamp::now()))
            .delete()
            .exec(&mut db)
            .await
            .map_err(backend)?;
        Ok(())
    }
}
