use sea_orm_migration::{prelude::*, schema::*};

#[derive(DeriveMigrationName)]
pub struct Migration;

// 識別子。エンティティとは独立に書く (過去のマイグレーションが、後のエンティティ変更で
// 意味を変えないようにするため。create_table_from_entity を使わない理由)。
#[derive(DeriveIden)]
enum Users {
    Table,
    Id,
    Name,
    Image,
    AuthHash,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum Accounts {
    Table,
    Id,
    UserId,
    Provider,
    ProviderAccountId,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum Tasks {
    Table,
    Id,
    UserId,
    Description,
    Done,
    CreatedAt,
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(Users::Table)
                    .col(big_integer(Users::Id).primary_key().auto_increment())
                    .col(text(Users::Name))
                    .col(text_null(Users::Image))
                    .col(string_len(Users::AuthHash, 64))
                    .col(timestamp_with_time_zone(Users::CreatedAt).default(Expr::current_timestamp()))
                    .col(timestamp_with_time_zone(Users::UpdatedAt).default(Expr::current_timestamp()))
                    .to_owned(),
            )
            .await?;

        manager
            .create_table(
                Table::create()
                    .table(Accounts::Table)
                    .col(big_integer(Accounts::Id).primary_key().auto_increment())
                    .col(big_integer(Accounts::UserId))
                    .col(string_len(Accounts::Provider, 32))
                    .col(string_len(Accounts::ProviderAccountId, 255))
                    .col(timestamp_with_time_zone(Accounts::CreatedAt).default(Expr::current_timestamp()))
                    .col(timestamp_with_time_zone(Accounts::UpdatedAt).default(Expr::current_timestamp()))
                    .foreign_key(
                        ForeignKey::create()
                            .name("accounts_user_id_fkey")
                            .from(Accounts::Table, Accounts::UserId)
                            .to(Users::Table, Users::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("accounts_provider_account_key")
                    .table(Accounts::Table)
                    .col(Accounts::Provider)
                    .col(Accounts::ProviderAccountId)
                    .unique()
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("accounts_user_id_idx")
                    .table(Accounts::Table)
                    .col(Accounts::UserId)
                    .to_owned(),
            )
            .await?;

        manager
            .create_table(
                Table::create()
                    .table(Tasks::Table)
                    .col(big_integer(Tasks::Id).primary_key().auto_increment())
                    .col(big_integer(Tasks::UserId))
                    // 上限は文字数 (char_length) で守る。VARCHAR(512) でも PG は文字数で数えるが、
                    // 1〜512 の両端を 1 か所で表すため CHECK にまとめる。
                    .col(text(Tasks::Description).check(Expr::cust(
                        r#"char_length("description") BETWEEN 1 AND 512"#,
                    )))
                    .col(boolean(Tasks::Done).default(false))
                    .col(timestamp_with_time_zone(Tasks::CreatedAt).default(Expr::current_timestamp()))
                    .foreign_key(
                        ForeignKey::create()
                            .name("tasks_user_id_fkey")
                            .from(Tasks::Table, Tasks::UserId)
                            .to(Users::Table, Users::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("tasks_user_id_idx")
                    .table(Tasks::Table)
                    .col(Tasks::UserId)
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        for t in [Tasks::Table.into_iden(), Accounts::Table.into_iden(), Users::Table.into_iden()] {
            manager.drop_table(Table::drop().table(t).to_owned()).await?;
        }
        Ok(())
    }
}
