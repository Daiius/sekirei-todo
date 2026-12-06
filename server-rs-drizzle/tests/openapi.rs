//! drizzle-rs 版の OpenAPI spec が Toasty 版 (`../server-rs/openapi.json`) と一致すること。
//! HTTP の外から見て同じ API である、の機械的な確認 (DB 不要)。

#[test]
fn openapi_matches_toasty_version() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../server-rs/openapi.json");
    let Ok(expected) = std::fs::read_to_string(path) else {
        // Docker のビルドコンテキストなど、隣のディレクトリが無い環境では比較しない。
        eprintln!("skip: {path} が無い");
        return;
    };
    let expected: serde_json::Value = serde_json::from_str(&expected).unwrap();
    let actual = serde_json::to_value(server_rs_drizzle::app::openapi()).unwrap();
    assert_eq!(actual, expected);
}
