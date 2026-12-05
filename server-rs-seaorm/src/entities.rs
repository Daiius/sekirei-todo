//! SeaORM 2 のエンティティ (dense 形式)。
//!
//! **スキーマの正典はこのファイル。** `cargo run -- schema` がここから「あるべきスキーマ」の SQL を出し
//! (`src/schema.rs`)、`scripts/generate-migration.sh` が前回のスナップショット (`schema/schema.sql`) との
//! 差分を psqldef で計算して `migrations/` に SQL を書く。DB にだけ効く属性 (長さ・DEFAULT・CHECK) も
//! ここに書く:
//! - 長さ: `column_type = "String(StringLen::N(64))"`
//! - DEFAULT: `default_expr = "Expr::current_timestamp()"` / `default_value = false`
//! - CHECK: `extra = "CONSTRAINT <名前> CHECK (..)"` (列定義の末尾にそのまま連結される)
//! - 列名の変更: `renamed_from = "old"` (psqldef の `-- @renamed from=old` 注釈に変換する)
//!
//! created_at / updated_at の初期値は DB の DEFAULT (CURRENT_TIMESTAMP) に任せ、INSERT では
//! NotSet のまま送って RETURNING で受け取る。DEFAULT は UPDATE には効かないので、updated_at は
//! `before_save` で入れる (Toasty の `#[update(Timestamp::now())]` に相当)。

use sea_orm::{ActiveModelTrait, DbErr, EntityTrait, Value};

/// UPDATE のときだけ `col` を現在時刻にする。何も変わっていない ActiveModel には触らない
/// (触ると、本来 no-op の update が UPDATE を発行するようになる)。
/// 列は `Column` 値で動的に指すので、型の不一致は実行時 (`try_set` の DbErr::Type) にしか分からない。
fn touch<A: ActiveModelTrait>(
    mut am: A,
    insert: bool,
    col: <A::Entity as EntityTrait>::Column,
) -> Result<A, DbErr> {
    if !insert && am.is_changed() {
        am.try_set(col, Value::from(time::OffsetDateTime::now_utc()))?;
    }
    Ok(am)
}

pub mod user {
    use sea_orm::entity::prelude::*;

    #[sea_orm::model]
    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "users")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        #[sea_orm(column_type = "Text")]
        pub name: String,
        #[sea_orm(column_type = "Text", nullable)]
        pub image: Option<String>,
        /// 作り直すとその user の既存セッションがすべて無効になる (全端末ログアウト)。
        #[sea_orm(column_type = "String(StringLen::N(64))")]
        pub auth_hash: String,
        #[sea_orm(default_expr = "Expr::current_timestamp()")]
        pub created_at: TimeDateTimeWithTimeZone,
        #[sea_orm(default_expr = "Expr::current_timestamp()")]
        pub updated_at: TimeDateTimeWithTimeZone,
        #[sea_orm(has_many)]
        pub accounts: HasMany<super::account::Entity>,
        #[sea_orm(has_many)]
        pub tasks: HasMany<super::task::Entity>,
    }

    // ⚠ ActiveModelBehavior は async_trait のトレイトなので、hook を書くなら impl 側にも
    // 属性が要る (rustdoc の例には付いておらず、E0195 になる)。
    #[async_trait::async_trait]
    impl ActiveModelBehavior for ActiveModel {
        async fn before_save<C>(self, _db: &C, insert: bool) -> Result<Self, DbErr>
        where
            C: ConnectionTrait,
        {
            super::touch(self, insert, Column::UpdatedAt)
        }
    }
}

pub mod account {
    use sea_orm::entity::prelude::*;

    /// 外部 IdP のアカウント。(provider, provider_account_id) で一意。
    #[sea_orm::model]
    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "accounts")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        #[sea_orm(indexed)]
        pub user_id: i64,
        #[sea_orm(belongs_to, from = "user_id", to = "id", on_delete = "Cascade")]
        pub user: BelongsTo<super::user::Entity>,
        #[sea_orm(column_type = "String(StringLen::N(32))", unique_key = "provider_account")]
        pub provider: String,
        #[sea_orm(column_type = "String(StringLen::N(255))", unique_key = "provider_account")]
        pub provider_account_id: String,
        #[sea_orm(default_expr = "Expr::current_timestamp()")]
        pub created_at: TimeDateTimeWithTimeZone,
        #[sea_orm(default_expr = "Expr::current_timestamp()")]
        pub updated_at: TimeDateTimeWithTimeZone,
    }

    // ⚠ ActiveModelBehavior は async_trait のトレイトなので、hook を書くなら impl 側にも
    // 属性が要る (rustdoc の例には付いておらず、E0195 になる)。
    #[async_trait::async_trait]
    impl ActiveModelBehavior for ActiveModel {
        async fn before_save<C>(self, _db: &C, insert: bool) -> Result<Self, DbErr>
        where
            C: ConnectionTrait,
        {
            super::touch(self, insert, Column::UpdatedAt)
        }
    }
}

pub mod task {
    use sea_orm::entity::prelude::*;

    #[sea_orm::model]
    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "tasks")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        #[sea_orm(indexed)]
        pub user_id: i64,
        #[sea_orm(belongs_to, from = "user_id", to = "id", on_delete = "Cascade")]
        pub user: BelongsTo<super::user::Entity>,
        // 上限は文字数 (char_length) で守る。1〜512 の両端を 1 か所で表すため CHECK にまとめる。
        #[sea_orm(
            column_type = "Text",
            extra = "CONSTRAINT tasks_description_check CHECK (char_length(description) BETWEEN 1 AND 512)"
        )]
        pub description: String,
        #[sea_orm(default_value = false)]
        pub done: bool,
        pub due_at: Option<TimeDateTimeWithTimeZone>,
        #[sea_orm(default_expr = "Expr::current_timestamp()")]
        pub created_at: TimeDateTimeWithTimeZone,
    }

    impl ActiveModelBehavior for ActiveModel {}
}
