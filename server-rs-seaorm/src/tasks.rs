//! タスク CRUD。すべてログイン必須 (`CurrentUser`)。
//! 他人のタスクには触れないよう、更新・削除は必ず (id, user_id) の両方で絞る。

use axum::{Json, extract::{Path, State}, http::StatusCode};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, DbErr, EntityTrait, QueryFilter, QueryOrder, Set,
};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    app::AppState,
    auth::CurrentUser,
    entities::task,
    error::{AppError, AppJson, AppResult, ErrorBody},
};

const DESCRIPTION_MAX: usize = 512;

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

impl From<task::Model> for Task {
    fn from(t: task::Model) -> Self {
        Self { id: t.id, description: t.description, done: t.done, created_at: t.created_at }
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

fn validate_description(d: &str) -> AppResult<()> {
    let len = d.chars().count();
    if len == 0 || len > DESCRIPTION_MAX {
        return Err(AppError::BadRequest(format!("description は 1〜{DESCRIPTION_MAX} 文字")));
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
    let tasks = task::Entity::find()
        .filter(task::Column::UserId.eq(user.id))
        .order_by_asc(task::Column::CreatedAt)
        .order_by_asc(task::Column::Id)
        .all(&state.db)
        .await?;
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
    // done / created_at は NotSet のまま = DB の DEFAULT が入り、RETURNING で戻ってくる。
    let task = task::ActiveModel {
        user_id: Set(user.id),
        description: Set(body.description),
        ..Default::default()
    }
    .insert(&state.db)
    .await?;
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
    let task = owned_task(&state.db, user.id, id).await?;
    let mut am: task::ActiveModel = task.into();
    // set_if_not_equals: 値が同じなら Unchanged のまま = UPDATE の SET 句に載らない。
    // 1 列も変わらなければ update() は UPDATE を出さず、主キーで引き直した行を返す。
    if let Some(description) = patch.description {
        am.description.set_if_not_equals(description);
    }
    if let Some(done) = patch.done {
        am.done.set_if_not_equals(done);
    }
    match am.update(&state.db).await {
        Ok(task) => Ok(Json(task.into())),
        // owned_task と UPDATE の間に消された場合。
        Err(DbErr::RecordNotUpdated | DbErr::RecordNotFound(_)) => Err(AppError::NotFound),
        Err(e) => Err(e.into()),
    }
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
    // (id, user_id) で絞った DELETE 1 本。0 行なら他人のタスクか存在しない → 404。
    let res = task::Entity::delete_many()
        .filter(task::Column::Id.eq(id))
        .filter(task::Column::UserId.eq(user.id))
        .exec(&state.db)
        .await?;
    if res.rows_affected == 0 {
        return Err(AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// 自分のタスクだけを引く。他人のタスクは「存在しない」と同じ扱い (404) にする。
async fn owned_task(db: &DatabaseConnection, user_id: i64, id: i64) -> AppResult<task::Model> {
    task::Entity::find_by_id(id)
        .filter(task::Column::UserId.eq(user_id))
        .one(db)
        .await?
        .ok_or(AppError::NotFound)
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
