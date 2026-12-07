//! タスク CRUD。すべてログイン必須 (`CurrentUser`)。
//! 他人のタスクには触れないよう、更新・削除は必ず (id, user_id) の両方で絞る。

use axum::{Json, extract::{Path, State}, http::StatusCode};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    app::AppState,
    auth::CurrentUser,
    error::{AppError, AppJson, AppResult, ErrorBody},
    models,
};

pub const DESCRIPTION_MAX: usize = 512;

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: i64,
    pub description: String,
    pub done: bool,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
}

impl From<models::Task> for Task {
    fn from(t: models::Task) -> Self {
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

/// 1〜512 文字 (文字数で数える)。DB の CHECK 制約と同じ規則。
pub fn validate_description(d: &str) -> AppResult<()> {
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
    let mut db = state.db.clone();
    let tasks = list_for_user(&mut db, user.id).await?;
    Ok(Json(tasks.into_iter().map(Into::into).collect()))
}

/// user のタスクを作成順 (created_at, id) で返す。
pub async fn list_for_user(db: &mut toasty::Db, user_id: i64) -> Result<Vec<models::Task>, toasty::Error> {
    let mut tasks = models::Task::filter_by_user_id(user_id).exec(db).await?;
    tasks.sort_by_key(|t| (t.created_at, t.id));
    Ok(tasks)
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
    let mut db = state.db.clone();
    let task = toasty::create!(models::Task { user_id: user.id, description: body.description })
        .exec(&mut db)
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
    let mut db = state.db.clone();
    let mut task = owned_task(&mut db, user.id, id).await?;
    match (patch.description, patch.done) {
        (Some(description), Some(done)) => toasty::update!(task { description, done }).exec(&mut db).await?,
        (Some(description), None) => toasty::update!(task { description }).exec(&mut db).await?,
        (None, Some(done)) => toasty::update!(task { done }).exec(&mut db).await?,
        (None, None) => {}
    }
    Ok(Json(task.into()))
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
    let mut db = state.db.clone();
    let task = owned_task(&mut db, user.id, id).await?;
    task.delete().exec(&mut db).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// 自分のタスクだけを引く。他人のタスクは「存在しない」と同じ扱い (404) にする。
pub async fn owned_task(db: &mut toasty::Db, user_id: i64, id: i64) -> AppResult<models::Task> {
    models::Task::filter_by_id(id)
        .filter(models::Task::fields().user_id().eq(user_id))
        .first()
        .exec(db)
        .await?
        .ok_or(AppError::NotFound)
}
