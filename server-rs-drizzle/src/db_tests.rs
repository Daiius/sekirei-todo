//! 実 Postgres を使うテスト。`TEST_DATABASE_URL` が要る (無ければ失敗する。`testing` を参照)。
//! テストごとに使い捨ての database を作り、`drizzle/` のマイグレーションを流してから走る。

use std::collections::HashMap;

use time::{Duration, OffsetDateTime};
use tower_sessions::{
    ExpiredDeletion, SessionStore,
    session::{Id, Record},
};

use crate::{
    auth::upsert_user,
    db,
    error::AppError,
    session_store::DrizzleSessionStore,
    tasks::{self, TaskPatch},
    testing::TestDb,
};

/// 同じ database に 2 回流しても何もしない (適用済みは履歴で飛ばす)。
#[tokio::test]
async fn migrate_is_idempotent() {
    let t = TestDb::new().await;
    let mut config: tokio_postgres::Config = std::env::var(crate::testing::TEST_DATABASE_URL)
        .unwrap()
        .parse()
        .unwrap();
    config.dbname(t.name());
    db::migrate_with_config(&config).await.unwrap();
}

#[tokio::test]
async fn upsert_user_creates_once_and_follows_the_idp() {
    let t = TestDb::new().await;
    let mut conn = t.pool.get().await.unwrap();

    let a = upsert_user(&mut conn, "github", "1", "A".into(), Some("img".into()))
        .await
        .unwrap();
    assert_eq!(a.image.as_deref(), Some("img"));
    // 同じ (provider, id) なら同じ user。名前とアイコンは最新値に揃う (NULL に戻すのも含む)。
    let a2 = upsert_user(&mut conn, "github", "1", "A2".into(), None)
        .await
        .unwrap();
    assert_eq!(a2.id, a.id);
    assert_eq!(a2.name, "A2");
    assert_eq!(a2.image, None);
    assert_eq!(a2.auth_hash, a.auth_hash);
    // provider が違えば別人。
    let b = upsert_user(&mut conn, "dev", "1", "B".into(), None)
        .await
        .unwrap();
    assert_ne!(b.id, a.id);
}

#[tokio::test]
async fn tasks_are_scoped_to_their_owner() {
    let t = TestDb::new().await;
    let mut conn = t.pool.get().await.unwrap();
    let me = upsert_user(&mut conn, "dev", "me", "Me".into(), None)
        .await
        .unwrap();
    let other = upsert_user(&mut conn, "dev", "other", "Other".into(), None)
        .await
        .unwrap();

    let first = tasks::insert_task(&conn, me.id, "一つ目".into())
        .await
        .unwrap();
    assert!(!first.done);
    let second = tasks::insert_task(&conn, me.id, "二つ目".into())
        .await
        .unwrap();
    let theirs = tasks::insert_task(&conn, other.id, "theirs".into())
        .await
        .unwrap();

    let mine: Vec<i64> = tasks::list_for_user(&conn, me.id)
        .await
        .unwrap()
        .iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(mine, vec![first.id, second.id]);

    let patch = |description: Option<&str>, done: Option<bool>| TaskPatch {
        description: description.map(Into::into),
        done,
    };
    let updated = tasks::update_owned(&conn, me.id, first.id, patch(Some("書き換え"), Some(true)))
        .await
        .unwrap();
    assert_eq!(updated.description, "書き換え");
    assert!(updated.done);
    assert_eq!(updated.created_at, first.created_at);
    // 何も変えない patch は現在の行を返す。
    let same = tasks::update_owned(&conn, me.id, first.id, patch(None, None))
        .await
        .unwrap();
    assert_eq!(same.description, "書き換え");

    // 他人のタスクは更新も削除も 404 で、触れない。
    assert!(matches!(
        tasks::update_owned(&conn, me.id, theirs.id, patch(Some("x"), None)).await,
        Err(AppError::NotFound)
    ));
    assert!(matches!(
        tasks::update_owned(&conn, me.id, theirs.id, patch(None, None)).await,
        Err(AppError::NotFound)
    ));
    assert!(matches!(
        tasks::delete_owned(&conn, me.id, theirs.id).await,
        Err(AppError::NotFound)
    ));
    let still = tasks::owned_task(&conn, other.id, theirs.id).await.unwrap();
    assert_eq!(still.description, "theirs");

    tasks::delete_owned(&conn, me.id, second.id).await.unwrap();
    assert!(matches!(
        tasks::delete_owned(&conn, me.id, second.id).await,
        Err(AppError::NotFound)
    ));
    assert_eq!(tasks::list_for_user(&conn, me.id).await.unwrap().len(), 1);
}

/// 文字数の上限は DB の CHECK でも守られる (アプリの検証を通らない書き込みに対して)。
#[tokio::test]
async fn description_check_constraint_counts_chars() {
    let t = TestDb::new().await;
    let mut conn = t.pool.get().await.unwrap();
    let me = upsert_user(&mut conn, "dev", "me", "Me".into(), None)
        .await
        .unwrap();
    tasks::insert_task(&conn, me.id, "あ".repeat(512))
        .await
        .unwrap();
    assert!(
        tasks::insert_task(&conn, me.id, "あ".repeat(513))
            .await
            .is_err()
    );
    assert!(
        tasks::insert_task(&conn, me.id, String::new())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn session_store_round_trip() {
    let t = TestDb::new().await;
    let store = DrizzleSessionStore::new(t.pool.clone());
    let mut data = HashMap::new();
    data.insert("k".to_owned(), serde_json::json!("v"));
    let mut record = Record {
        id: Id::default(),
        data,
        expiry_date: OffsetDateTime::now_utc() + Duration::hours(1),
    };
    store.create(&mut record).await.unwrap();
    let loaded = store.load(&record.id).await.unwrap().expect("loaded");
    assert_eq!(loaded.data["k"], "v");

    record.data.insert("k".to_owned(), serde_json::json!("w"));
    store.save(&record).await.unwrap();
    assert_eq!(
        store.load(&record.id).await.unwrap().unwrap().data["k"],
        "w"
    );

    // 期限切れは読めず、掃除で消える。
    let mut expired = Record {
        id: Id::default(),
        data: HashMap::new(),
        expiry_date: OffsetDateTime::now_utc() - Duration::seconds(1),
    };
    store.create(&mut expired).await.unwrap();
    assert!(store.load(&expired.id).await.unwrap().is_none());
    store.delete_expired().await.unwrap();
    assert!(store.load(&record.id).await.unwrap().is_some());

    store.delete(&record.id).await.unwrap();
    assert!(store.load(&record.id).await.unwrap().is_none());
}

/// 後始末: Drop で database ごと消える。
#[tokio::test]
async fn test_database_is_dropped() {
    let t = TestDb::new().await;
    let name = t.name().to_owned();
    drop(t);
    let url = std::env::var(crate::testing::TEST_DATABASE_URL).unwrap();
    let (client, connection) = tokio_postgres::connect(&url, tokio_postgres::NoTls)
        .await
        .unwrap();
    tokio::spawn(connection);
    let rows = client
        .query("SELECT 1 FROM pg_database WHERE datname = $1", &[&name])
        .await
        .unwrap();
    assert!(rows.is_empty(), "{name} が残っている");
}
