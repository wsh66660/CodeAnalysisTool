//! SQLite Repository：项目和版本管理、文件索引、符号索引的持久化。
//!
//! 图分析在内存中执行（cat-cpg 阶段），数据库只承担持久化与版本管理。

use cat_core::{CatError, CatResult};
use cat_ir::Program;
use sqlx::sqlite::{SqliteJournalMode, SqlitePool, SqlitePoolOptions, SqliteRow};
use sqlx::Row;

pub struct SqliteRepository {
    pool: SqlitePool,
}

impl SqliteRepository {
    pub async fn connect(url: &str) -> CatResult<Self> {
        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .after_connect(|conn, _| {
                Box::pin(async move {
                    sqlx::query("PRAGMA foreign_keys = ON").execute(conn).await?;
                    Ok(())
                })
            })
            .connect_with(
                url
                    .parse::<sqlx::sqlite::SqliteConnectOptions>()
                    .map_err(|e| CatError::Storage(e.to_string()))?
                    .create_if_missing(true)
                    .journal_mode(SqliteJournalMode::Wal),
            )
            .await
            .map_err(|e| CatError::Storage(e.to_string()))?;
        let repo = Self { pool };
        repo.migrate().await?;
        Ok(repo)
    }

    pub async fn connect_path(path: &str) -> CatResult<Self> {
        Self::connect(&format!("sqlite://{path}")).await
    }

    async fn migrate(&self) -> CatResult<()> {
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS projects (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                language TEXT NOT NULL,
                created_at TEXT NOT NULL
            )",
        )
        .execute(&self.pool)
        .await
        .map_err(db)?;
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS analysis_versions (
                id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL,
                revision TEXT NOT NULL,
                base_revision TEXT,
                status TEXT NOT NULL,
                created_at TEXT NOT NULL
            )",
        )
        .execute(&self.pool)
        .await
        .map_err(db)?;
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS source_files (
                id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL,
                version_id TEXT NOT NULL,
                path TEXT NOT NULL,
                content_hash TEXT NOT NULL,
                language TEXT NOT NULL,
                size INTEGER NOT NULL
            )",
        )
        .execute(&self.pool)
        .await
        .map_err(db)?;
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS symbols (
                id TEXT NOT NULL,
                project_id TEXT NOT NULL,
                version_id TEXT NOT NULL,
                symbol_type TEXT NOT NULL,
                qualified_name TEXT NOT NULL,
                signature TEXT,
                file_path TEXT NOT NULL,
                start_line INTEGER NOT NULL,
                end_line INTEGER NOT NULL
            )",
        )
        .execute(&self.pool)
        .await
        .map_err(db)?;
        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_symbols_qname ON symbols (qualified_name)",
        )
        .execute(&self.pool)
        .await
        .map_err(db)?;
        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_files_version ON source_files (project_id, version_id)",
        )
        .execute(&self.pool)
        .await
        .map_err(db)?;
        Ok(())
    }

    pub async fn upsert_project(
        &self,
        id: &str,
        name: &str,
        language: &str,
    ) -> CatResult<()> {
        sqlx::query("INSERT INTO projects (id, name, language, created_at) VALUES (?, ?, ?, ?) ON CONFLICT(id) DO UPDATE SET name = excluded.name, language = excluded.language")
            .bind(id)
            .bind(name)
            .bind(language)
            .bind(now())
            .execute(&self.pool)
            .await
            .map_err(db)?;
        Ok(())
    }

    pub async fn create_version(
        &self,
        id: &str,
        project_id: &str,
        revision: &str,
        base_revision: Option<&str>,
    ) -> CatResult<()> {
        sqlx::query("INSERT INTO analysis_versions (id, project_id, revision, base_revision, status, created_at) VALUES (?, ?, ?, ?, ?, ?)")
            .bind(id)
            .bind(project_id)
            .bind(revision)
            .bind(base_revision)
            .bind("RUNNING")
            .bind(now())
            .execute(&self.pool)
            .await
            .map_err(db)?;
        Ok(())
    }

    pub async fn finish_version(&self, id: &str, status: &str) -> CatResult<()> {
        sqlx::query("UPDATE analysis_versions SET status = ? WHERE id = ?")
            .bind(status)
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(db)?;
        Ok(())
    }

    /// 一次性持久化 Program 的符号索引，并将版本标记为 COMPLETED。
    pub async fn save_program(
        &self,
        version_id: &str,
        program: &Program,
    ) -> CatResult<()> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| CatError::Storage(e.to_string()))?;
        for symbol in &program.symbols {
            sqlx::query(
                "INSERT INTO symbols (id, project_id, version_id, symbol_type, qualified_name, signature, file_path, start_line, end_line)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&symbol.id.0)
            .bind(program.project_id.0.as_str())
            .bind(version_id)
            .bind(symbol_type_name(&symbol.kind))
            .bind(&symbol.qualified_name)
            .bind(symbol.signature.as_deref())
            .bind(&symbol.location.file_path)
            .bind(symbol.location.start_line as i64)
            .bind(symbol.location.end_line as i64)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        }
        tx.commit().await.map_err(db)?;
        self.finish_version(version_id, "COMPLETED").await
    }

    pub async fn find_symbols(
        &self,
        project_id: &str,
        version_id: &str,
        query: &str,
    ) -> CatResult<Vec<SqliteRow>> {
        let pattern = format!("%{query}%");
        sqlx::query(
            "SELECT symbol_type, qualified_name, signature, file_path, start_line, end_line
             FROM symbols
             WHERE project_id = ? AND version_id = ? AND qualified_name LIKE ?
             ORDER BY qualified_name",
        )
        .bind(project_id)
        .bind(version_id)
        .bind(pattern)
        .fetch_all(&self.pool)
        .await
        .map_err(db)
    }
}

fn symbol_type_name(kind: &cat_ir::SymbolKind) -> &'static str {
    match kind {
        cat_ir::SymbolKind::Package => "package",
        cat_ir::SymbolKind::Class => "class",
        cat_ir::SymbolKind::Interface => "interface",
        cat_ir::SymbolKind::Enum => "enum",
        cat_ir::SymbolKind::Method => "method",
        cat_ir::SymbolKind::Constructor => "constructor",
        cat_ir::SymbolKind::Field => "field",
        cat_ir::SymbolKind::Parameter => "parameter",
        cat_ir::SymbolKind::LocalVariable => "variable",
    }
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// sqlite 行对字段名的容错读取示例（供查询命令使用）。
pub fn row_string(row: &SqliteRow, column: &str) -> String {
    row.try_get::<String, _>(column).unwrap_or_default()
}

/// sqlite 行对整数字段的容错读取。
pub fn row_i64(row: &SqliteRow, column: &str) -> i64 {
    row.try_get::<i64, _>(column).unwrap_or(0)
}

fn db(e: sqlx::Error) -> CatError {
    CatError::Storage(e.to_string())
}
