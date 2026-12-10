use anyhow::{Context, bail};

/// 実行時設定。すべて環境変数から読む。
#[derive(Debug, Clone)]
pub struct Config {
    pub database_url: String,
    /// ブラウザから見える公開オリジン (= Next.js のオリジン)。OAuth の redirect_uri と
    /// cookie の Secure 判定に使う。API 自身のホスト名ではない。
    pub public_origin: String,
    pub github_client_id: String,
    pub github_client_secret: String,
    pub port: u16,
}

impl Config {
    /// DB 接続先だけを読む (migrate 用)。
    pub fn database_url() -> anyhow::Result<String> {
        if let Ok(url) = std::env::var("DATABASE_URL") {
            return Ok(url);
        }
        // compose では postgres コンテナと同じ env_file (POSTGRES_*) を共有し、
        // 接続 URL はここで組み立てる (env_file の値を compose 側で補間できないため)。
        let user = env("POSTGRES_USER")?;
        let password = env("POSTGRES_PASSWORD")?;
        let db = env("POSTGRES_DB")?;
        let host = std::env::var("DB_HOST").unwrap_or_else(|_| "localhost".into());
        if password.contains(['@', '/', ':', '%', '?', '#']) {
            bail!(
                "POSTGRES_PASSWORD に URL 予約文字が含まれている (英数字で作り直すか DATABASE_URL を使う)"
            );
        }
        Ok(format!(
            "postgresql://{user}:{password}@{host}:5432/{db}?sslmode=disable"
        ))
    }

    pub fn from_env() -> anyhow::Result<Self> {
        let public_origin = env("PUBLIC_ORIGIN")?.trim_end_matches('/').to_string();
        Ok(Self {
            database_url: Self::database_url()?,
            public_origin,
            github_client_id: env("GITHUB_CLIENT_ID")?,
            github_client_secret: env("GITHUB_CLIENT_SECRET")?,
            port: std::env::var("PORT")
                .ok()
                .map(|p| p.parse())
                .transpose()
                .context("PORT")?
                .unwrap_or(4000),
        })
    }

    pub fn is_https(&self) -> bool {
        self.public_origin.starts_with("https://")
    }
}

fn env(key: &str) -> anyhow::Result<String> {
    std::env::var(key).with_context(|| format!("環境変数 {key} が未設定"))
}
