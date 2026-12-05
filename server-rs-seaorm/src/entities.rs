//! SeaORM 2 のエンティティ (dense 形式)。
//!
//! ⚠ エンティティは「Rust から見た表の形」で、DB のスキーマはマイグレーション
//! (`migration/`) が正典。両者は別々に書くので、ずれないよう人が揃える
//! (Toasty のように片方から片方を生成する仕組みは無い)。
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
        pub auth_hash: String,
        pub created_at: TimeDateTimeWithTimeZone,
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
        pub user_id: i64,
        #[sea_orm(belongs_to, from = "user_id", to = "id", on_delete = "Cascade")]
        pub user: BelongsTo<super::user::Entity>,
        #[sea_orm(unique_key = "provider_account")]
        pub provider: String,
        #[sea_orm(unique_key = "provider_account")]
        pub provider_account_id: String,
        pub created_at: TimeDateTimeWithTimeZone,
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
        pub user_id: i64,
        #[sea_orm(belongs_to, from = "user_id", to = "id", on_delete = "Cascade")]
        pub user: BelongsTo<super::user::Entity>,
        #[sea_orm(column_type = "Text")]
        pub description: String,
        pub done: bool,
        pub created_at: TimeDateTimeWithTimeZone,
    }

    impl ActiveModelBehavior for ActiveModel {}
}
