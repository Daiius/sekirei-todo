//! エンティティ (`entities.rs`) から「あるべきスキーマ」(desired) の SQL を組み立てる。DB 接続は不要。
//!
//! `scripts/generate-migration.sh` がこの出力を psqldef に渡し、前回のスナップショット
//! (`schema/schema.sql`) との差分を `migrations/` に書く。
//!
//! SeaORM の公開 API (`Schema::get_column_def` / `create_index_from_entity` / `Relation::def`) を使い、
//! 次の 3 点だけを足している:
//! - **制約・index の名前を Postgres の慣例に寄せる。** SeaORM の既定 (`fk-tasks-user_id` /
//!   `idx-accounts-provider_account`) ではなく `tasks_user_id_fkey` / `accounts_provider_account_key` /
//!   `tasks_user_id_idx`。手書き DSL 時代の初回マイグレーションと同じ名前にするため
//!   (既存の DB をそのまま引き継げる)。dense 形式の `belongs_to` は `fk_name` を受け付けない。
//! - **1 列 1 行に整形する。** sea-query は CREATE TABLE を 1 行で出す。スナップショットの git diff を
//!   読めるようにし、psqldef の行末注釈 (`-- @renamed from=..`) を列に付けられるようにする。
//! - **`renamed_from` を psqldef の注釈に変換する。** SeaORM は列コメント `renamed_from "old"` として
//!   運ぶ (`schema-sync` が読むのと同じ形)。

use sea_orm::{
    DbBackend, EntityTrait, Iterable, PrimaryKeyArity, PrimaryKeyToColumn,
    PrimaryKeyTrait, RelationTrait, Schema,
    sea_query::{Index, PostgresQueryBuilder, Table, TableCreateStatement},
};

use crate::entities::{account, task, user};

/// desired スキーマ全体。テーブルの順序は FK の参照先が先になるように並べる
/// (psqldef は並べ替えるが、そのまま psql に流しても通る形にしておく)。
pub fn desired_schema() -> String {
    let schema = Schema::new(DbBackend::Postgres);
    let mut out = String::from(
        "-- このファイルは生成物 (cargo run -- schema)。手で編集しない。\n\
         -- スキーマの正典は src/entities.rs。\n",
    );
    out += &entity_sql(&schema, user::Entity);
    out += &entity_sql(&schema, account::Entity);
    out += &entity_sql(&schema, task::Entity);
    out
}

fn entity_sql<E: EntityTrait>(schema: &Schema, entity: E) -> String {
    let table = entity.table_name();
    let mut stmt = Table::create();
    stmt.table(entity.table_ref());

    let mut renames = Vec::new();
    for column in E::Column::iter() {
        let def = schema.get_column_def::<E>(column);
        // ⚠ psqldef (v3.11.31) は列制約の UNIQUE の追加・削除を差分として拾わない
        // (`a int` → `a int UNIQUE` が "Nothing is modified")。index として出る unique_key を使わせる。
        assert!(
            !def.get_column_spec().unique,
            "{table}.{}: `unique` ではなく `unique_key = \"..\"` を使う (psqldef が列制約の UNIQUE の差分を拾わない)",
            def.get_column_name()
        );
        if let Some(from) = def
            .get_column_spec()
            .comment
            .as_deref()
            .and_then(|c| c.rsplit_once("renamed_from \"").map(|(_, s)| s))
            .and_then(|s| s.split_once('"').map(|(from, _)| from))
        {
            renames.push((def.get_column_name(), from.to_owned()));
        }
        stmt.col(def);
    }

    // 複合主キー (create_table_from_entity と同じ扱い)。
    if <<E::PrimaryKey as PrimaryKeyTrait>::ValueType as PrimaryKeyArity>::ARITY > 1 {
        let mut pk = Index::create();
        for key in E::PrimaryKey::iter() {
            pk.col(key.into_column());
        }
        stmt.primary_key(pk.name(format!("{table}_pkey")).primary());
    }

    for relation in E::Relation::iter() {
        let mut def = relation.def();
        if def.is_owner || def.skip_fk {
            continue;
        }
        if def.fk_name.is_none() {
            let cols: Vec<String> = def.from_col.iter().map(|c| c.to_string()).collect();
            def.fk_name = Some(format!("{table}_{}_fkey", cols.join("_")));
        }
        stmt.foreign_key(&mut def.into());
    }

    let mut out = format!("\n{}", pretty_create_table(&stmt, &renames));

    let indexes = schema.create_index_from_entity(entity);
    if !indexes.is_empty() {
        out += "\n";
    }
    for mut index in indexes {
        let unique = index.is_unique_key();
        let name = index.get_index_spec().get_name().unwrap_or_default().to_owned();
        let key = name.strip_prefix(&format!("idx-{table}-")).unwrap_or(&name).to_owned();
        index.name(format!("{table}_{key}_{}", if unique { "key" } else { "idx" }));
        out += &index.to_string(PostgresQueryBuilder);
        out += ";\n";
    }
    out
}

/// sea-query が 1 行で出す CREATE TABLE を、括弧の深さ 1 の `,` で区切って 1 項目 1 行にする。
/// `renames` の列には psqldef の行末注釈 `-- @renamed from=..` を付ける。
fn pretty_create_table(stmt: &TableCreateStatement, renames: &[(String, String)]) -> String {
    let sql = stmt.to_string(PostgresQueryBuilder);
    let open = sql.find('(').expect("CREATE TABLE has (");
    let close = sql.rfind(')').expect("CREATE TABLE has )");
    let (head, body) = (sql[..open].trim_end(), &sql[open + 1..close]);

    let mut items = Vec::new();
    let (mut depth, mut quoted, mut start) = (0usize, None::<char>, 0usize);
    for (i, ch) in body.char_indices() {
        match (quoted, ch) {
            (Some(q), c) if c == q => quoted = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quoted = Some(ch),
            (None, '(') => depth += 1,
            (None, ')') => depth -= 1,
            (None, ',') if depth == 0 => {
                items.push(body[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    items.push(body[start..].trim());

    let last = items.len() - 1;
    let mut out = format!("{head} (\n");
    for (i, item) in items.iter().enumerate() {
        out += "  ";
        out += item;
        if i != last {
            out += ",";
        }
        if let Some((_, from)) = renames
            .iter()
            .find(|(to, _)| item.starts_with(&format!("\"{to}\" ")))
        {
            out += &format!(" -- @renamed from={from}");
        }
        out += "\n";
    }
    out += ");\n";
    out
}

#[cfg(test)]
mod tests {
    /// エンティティを変えたのに `scripts/generate-migration.sh` を回していない、を検出する。
    #[test]
    fn snapshot_is_up_to_date() {
        let snapshot = include_str!("../schema/schema.sql");
        assert_eq!(
            super::desired_schema(),
            snapshot,
            "src/entities.rs と schema/schema.sql がずれている。\
             scripts/generate-migration.sh <name> でマイグレーションを生成すること"
        );
    }
}
