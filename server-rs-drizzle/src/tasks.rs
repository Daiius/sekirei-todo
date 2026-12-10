//! タスク CRUD。すべてログイン必須 (`CurrentUser`)。
//! 他人のタスクには触れないよう、更新・削除は必ず (id, user_id) の両方で絞る。
//!
//! DB の読み書きは `pub` の関数 ([`list_for_user`] など) にまとめ、HTTP ハンドラと
//! server-rs-topcoat の両方から使う (所有者の絞り込みを 1 箇所に保つ)。

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use drizzle::core::{
    asc,
    expr::{and, eq},
};
use drizzle::error::DrizzleError;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    app::AppState,
    auth::CurrentUser,
    db::Db,
    error::{AppError, AppJson, AppResult, ErrorBody},
    schema::{InsertTasks, Schema, SelectTasks, UpdateTasks, tasks_returning},
};

pub const DESCRIPTION_MAX: usize = 512;

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: i64,
    pub description: String,
    pub done: bool,
    // ⚠ `OffsetDateTime` の既定の serde は RFC3339 ではなく独自の配列形式になる。
    // OpenAPI 上は utoipa の `time` feature で `format: date-time` になるので、実際の
    // JSON もそれに合わせて RFC3339 文字列にする。(`///` にすると spec の description に漏れる)
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

impl From<SelectTasks> for Task {
    fn from(t: SelectTasks) -> Self {
        Self {
            id: t.id,
            description: t.description,
            done: t.done,
            created_at: t.created_at,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewTask {
    /// 1〜512 文字
    pub description: String,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskPatch {
    pub description: Option<String>,
    pub done: Option<bool>,
}

pub fn validate_description(d: &str) -> AppResult<()> {
    let len = d.chars().count();
    if len == 0 || len > DESCRIPTION_MAX {
        return Err(AppError::BadRequest(format!(
            "description は 1〜{DESCRIPTION_MAX} 文字"
        )));
    }
    Ok(())
}

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_tasks, create_task))
        .routes(routes!(update_task, delete_task))
}

/// 自分のタスク一覧 (作成順)。
#[utoipa::path(
    get,
    path = "/tasks",
    tag = "tasks",
    responses(
        (status = OK, body = Vec<Task>),
        (status = UNAUTHORIZED),
    ),
)]
async fn list_tasks(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
) -> AppResult<Json<Vec<Task>>> {
    let db = state.db.get().await?;
    let tasks = list_for_user(&db, user.id).await?;
    Ok(Json(tasks.into_iter().map(Into::into).collect()))
}

/// タスクを追加する。
#[utoipa::path(
    post,
    path = "/tasks",
    tag = "tasks",
    request_body = NewTask,
    responses(
        (status = CREATED, body = Task),
        (status = BAD_REQUEST, body = ErrorBody),
        (status = UNAUTHORIZED),
    ),
)]
async fn create_task(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    AppJson(body): AppJson<NewTask>,
) -> AppResult<(StatusCode, Json<Task>)> {
    validate_description(&body.description)?;
    let db = state.db.get().await?;
    let task = insert_task(&db, user.id, body.description).await?;
    Ok((StatusCode::CREATED, Json(task.into())))
}

/// タスクを部分更新する。
#[utoipa::path(
    patch,
    path = "/tasks/{id}",
    tag = "tasks",
    params(("id" = i64, Path)),
    request_body = TaskPatch,
    responses(
        (status = OK, body = Task),
        (status = BAD_REQUEST, body = ErrorBody),
        (status = UNAUTHORIZED),
        (status = NOT_FOUND, body = ErrorBody),
    ),
)]
async fn update_task(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<i64>,
    AppJson(patch): AppJson<TaskPatch>,
) -> AppResult<Json<Task>> {
    if let Some(d) = &patch.description {
        validate_description(d)?;
    }
    let db = state.db.get().await?;
    Ok(Json(update_owned(&db, user.id, id, patch).await?.into()))
}

/// タスクを削除する。
#[utoipa::path(
    delete,
    path = "/tasks/{id}",
    tag = "tasks",
    params(("id" = i64, Path)),
    responses(
        (status = NO_CONTENT),
        (status = UNAUTHORIZED),
        (status = NOT_FOUND, body = ErrorBody),
    ),
)]
async fn delete_task(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    let db = state.db.get().await?;
    delete_owned(&db, user.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// DB の読み書き (HTTP ハンドラと server-rs-topcoat が共有する)
// ---------------------------------------------------------------------------

/// 自分のタスク一覧 (作成順。同時刻は id 順)。
pub async fn list_for_user(db: &Db, user_id: i64) -> Result<Vec<SelectTasks>, DrizzleError> {
    let Schema { tasks, .. } = Schema::new();
    db.select(())
        .from(tasks)
        .r#where(eq(tasks.user_id, user_id))
        .order_by([asc(tasks.created_at), asc(tasks.id)])
        .all()
        .await
}

/// タスクを 1 件追加する。本文の検証 ([`validate_description`]) は呼び出し側で済ませておく
/// (DB の CHECK も同じ範囲を守るが、違反は 500 になる)。
pub async fn insert_task(db: &Db, user_id: i64, description: String) -> AppResult<SelectTasks> {
    let Schema { tasks, .. } = Schema::new();
    // done / created_at は DB の DEFAULT が入り、RETURNING で戻ってくる。
    let task: SelectTasks = db
        .insert(tasks)
        .value(InsertTasks::new(user_id, description))
        .returning(tasks_returning(tasks))
        .get()
        .await?
        .ok_or_else(|| anyhow::anyhow!("INSERT .. RETURNING returned no row"))?;
    Ok(task)
}

/// 自分のタスクを部分更新する。他人のタスク・存在しないタスクは [`AppError::NotFound`]。
/// 本文の検証は呼び出し側で済ませておく。
pub async fn update_owned(
    db: &Db,
    user_id: i64,
    id: i64,
    patch: TaskPatch,
) -> AppResult<SelectTasks> {
    let Schema { tasks, .. } = Schema::new();
    // UpdateTasks は「1 列以上 set した」ことを型で持つ (空の SET は書けない)。
    // 何も来なければ UPDATE を出さずに現在の行を返す。
    let set = match (patch.description, patch.done) {
        (None, None) => return owned_task(db, user_id, id).await,
        (Some(d), None) => UpdateTasks::default().with_description(d),
        (None, Some(done)) => UpdateTasks::default().with_done(done),
        (Some(d), Some(done)) => UpdateTasks::default().with_description(d).with_done(done),
    };
    // (id, user_id) で絞った UPDATE .. RETURNING 1 本。0 行なら他人のタスクか存在しない → 404。
    let task: Option<SelectTasks> = db
        .update(tasks)
        .set(set)
        .r#where(and(eq(tasks.id, id), eq(tasks.user_id, user_id)))
        .returning(tasks_returning(tasks))
        .get()
        .await?;
    task.ok_or(AppError::NotFound)
}

/// 自分のタスクを削除する。他人のタスク・存在しないタスクは [`AppError::NotFound`]。
pub async fn delete_owned(db: &Db, user_id: i64, id: i64) -> AppResult<()> {
    let Schema { tasks, .. } = Schema::new();
    // (id, user_id) で絞った DELETE 1 本。0 行なら他人のタスクか存在しない → 404。
    let deleted = db
        .delete(tasks)
        .r#where(and(eq(tasks.id, id), eq(tasks.user_id, user_id)))
        .execute()
        .await?;
    if deleted == 0 {
        return Err(AppError::NotFound);
    }
    Ok(())
}

/// 自分のタスクだけを引く。他人のタスクは「存在しない」と同じ扱い (404) にする。
pub async fn owned_task(db: &Db, user_id: i64, id: i64) -> AppResult<SelectTasks> {
    let Schema { tasks, .. } = Schema::new();
    let task: Option<SelectTasks> = db
        .select(())
        .from(tasks)
        .r#where(and(eq(tasks.id, id), eq(tasks.user_id, user_id)))
        .get()
        .await?;
    task.ok_or(AppError::NotFound)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn description_is_counted_in_chars() {
        assert!(validate_description("").is_err());
        assert!(validate_description(&"あ".repeat(DESCRIPTION_MAX)).is_ok());
        assert!(validate_description(&"あ".repeat(DESCRIPTION_MAX + 1)).is_err());
    }

    #[test]
    fn created_at_is_rfc3339() {
        let t = Task {
            id: 1,
            description: "x".into(),
            done: false,
            created_at: time::macros::datetime!(2026-12-06 01:02:03.456789 UTC),
        };
        let v = serde_json::to_value(&t).unwrap();
        assert_eq!(v["createdAt"], "2026-12-06T01:02:03.456789Z");
    }
}
