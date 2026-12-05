//! スキーマの正典。sea-orm-migration の Migrator。
//! 新しいマイグレーションはファイルを足して `migrations()` に並べる
//! (sea-orm-cli の `migrate generate` はこの雛形を作るだけで、差分からは生成しない)。

use sea_orm_migration::prelude::*;

mod m20261206_000001_init;

pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![Box::new(m20261206_000001_init::Migration)]
    }
}
