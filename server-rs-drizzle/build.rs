//! `drizzle::include_migrations!("./drizzle")` は既存の migration.sql の変更しか追跡しない
//! (proc macro はディレクトリを監視できない)。新しいマイグレーションのフォルダを足したときにも
//! 再ビルドされるよう、フォルダごと監視させる。
fn main() {
    println!("cargo:rerun-if-changed=drizzle");
}
