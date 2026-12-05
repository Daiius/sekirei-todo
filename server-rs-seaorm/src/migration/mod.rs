//! `migrations/*.sql` を名前順に適用する Migrator。
//!
//! SQL は `scripts/generate-migration.sh` が生成する (エンティティが正典。`src/schema.rs`)。
//! 各ファイルを 1 つの `MigrationTrait` として扱うので、適用済みの記録・冪等性・
//! 「1 本 = 1 トランザクション (Postgres)」は sea-orm-migration の `seaql_migrations` がそのまま持つ。
//! 記録される名前はファイル名から `.sql` を除いたもの。
//!
//! ⚠ 初回の `m20261206_000001_init.sql` は、以前の手書き DSL マイグレーション (同名) と同じスキーマに
//! なるように作ってある。既にそれを適用済みの DB は、記録された名前が一致するので再適用されない。

use sea_orm_migration::prelude::*;

include!(concat!(env!("OUT_DIR"), "/migrations.rs"));

struct SqlMigration {
    name: &'static str,
    sql: &'static str,
}

impl MigrationName for SqlMigration {
    fn name(&self) -> &str {
        self.name
    }
}

#[async_trait::async_trait]
impl MigrationTrait for SqlMigration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // 複数文をまとめて流す (simple query protocol)。Postgres では Migrator が
        // この呼び出しと seaql_migrations への記録を 1 つのトランザクションで包む。
        manager.get_connection().execute_unprepared(self.sql).await?;
        Ok(())
    }
    // down は書かない (既定の実装はエラーを返す)。戻すときは前向きのマイグレーションを足す。
}

pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        MIGRATIONS
            .iter()
            .map(|&(name, sql)| Box::new(SqlMigration { name, sql }) as Box<dyn MigrationTrait>)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::MIGRATIONS;

    #[test]
    fn migrations_are_sorted_and_start_with_init() {
        let names: Vec<&str> = MIGRATIONS.iter().map(|(n, _)| *n).collect();
        // 手書き DSL 時代の初回マイグレーションと同じ名前 (適用済みの DB が引き継げる)。
        assert_eq!(names.first(), Some(&"m20261206_000001_init"));
        assert!(names.windows(2).all(|w| w[0] < w[1]));
    }
}
