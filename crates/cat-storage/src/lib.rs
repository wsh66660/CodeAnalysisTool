//! SQLite Repository：项目和版本管理、文件索引、符号索引的持久化。
//!
//! 图分析在内存中执行（cat-cpg 阶段），数据库只承担持久化与版本管理。

pub mod mysql;

pub use mysql::MysqlRepository;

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
            "CREATE UNIQUE INDEX IF NOT EXISTS uq_symbols_version_id ON symbols (project_id, version_id, id)",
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
        // 图存储表预留（设计文档 13.4 节）：图分析在内存中执行，
        // 数据库承担持久化与版本管理。
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS graph_nodes (
                id TEXT NOT NULL,
                project_id TEXT NOT NULL,
                version_id TEXT NOT NULL,
                node_type TEXT NOT NULL,
                symbol_id TEXT,
                file_path TEXT,
                start_line INTEGER,
                end_line INTEGER,
                properties TEXT,
                PRIMARY KEY (project_id, version_id, id)
            )",
        )
        .execute(&self.pool)
        .await
        .map_err(db)?;
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS graph_edges (
                id TEXT NOT NULL,
                project_id TEXT NOT NULL,
                version_id TEXT NOT NULL,
                source_id TEXT NOT NULL,
                target_id TEXT NOT NULL,
                edge_type TEXT NOT NULL,
                properties TEXT,
                PRIMARY KEY (project_id, version_id, id)
            )",
        )
        .execute(&self.pool)
        .await
        .map_err(db)?;
        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_edges_src ON graph_edges (project_id, version_id, source_id, edge_type)",
        )
        .execute(&self.pool)
        .await
        .map_err(db)?;
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS analysis_dependencies (
                version_id TEXT NOT NULL,
                project_id TEXT NOT NULL,
                depends_on_version TEXT NOT NULL,
                file_path TEXT NOT NULL,
                content_hash TEXT NOT NULL,
                PRIMARY KEY (version_id, file_path)
            )",
        )
        .execute(&self.pool)
        .await
        .map_err(db)?;
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS file_hashes (
                project_id TEXT NOT NULL,
                version_id TEXT NOT NULL,
                path TEXT NOT NULL,
                content_hash TEXT NOT NULL,
                PRIMARY KEY (project_id, version_id, path)
            )",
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
            // 版本以 BUILDING 起步，查询端只读取 READY 版本
            .bind("BUILDING")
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

    /// 一次性持久化 Program 的符号索引。符号写入与版本状态更新在同一个
    /// 事务内原子发布；重复扫描同一版本时使用 Upsert，不产生重复记录。
    pub async fn save_program(
        &self,
        version_id: &str,
        program: &Program,
        status: &str,
    ) -> CatResult<()> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| CatError::Storage(e.to_string()))?;
        for symbol in &program.symbols {
            sqlx::query(
                "INSERT INTO symbols (id, project_id, version_id, symbol_type, qualified_name, signature, file_path, start_line, end_line)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
                 ON CONFLICT(project_id, version_id, id) DO UPDATE SET
                    symbol_type = excluded.symbol_type,
                    qualified_name = excluded.qualified_name,
                    signature = excluded.signature,
                    file_path = excluded.file_path,
                    start_line = excluded.start_line,
                    end_line = excluded.end_line",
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
        // 版本状态与索引数据在同一事务内发布，避免留下半成品版本
        sqlx::query("UPDATE analysis_versions SET status = ? WHERE id = ?")
            .bind(status)
            .bind(version_id)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        tx.commit().await.map_err(db)
    }

    /// 批量写入调用图边（幂等：同版本重复扫描先清理旧边）。
    pub async fn save_graph_edges(
        &self,
        project_id: &str,
        version_id: &str,
        edges: &[GraphEdgeRow],
    ) -> CatResult<()> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| CatError::Storage(e.to_string()))?;
        sqlx::query("DELETE FROM graph_edges WHERE project_id = ? AND version_id = ?")
            .bind(project_id)
            .bind(version_id)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        for edge in edges {
            sqlx::query(
                "INSERT INTO graph_edges (id, project_id, version_id, source_id, target_id, edge_type, properties)
                 VALUES (?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&edge.id)
            .bind(project_id)
            .bind(version_id)
            .bind(&edge.source_id)
            .bind(&edge.target_id)
            .bind(&edge.edge_type)
            .bind(&edge.properties)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        }
        tx.commit().await.map_err(db)
    }

    /// 查询某方法的出边（CALLS）。
    pub async fn find_call_edges(
        &self,
        project_id: &str,
        version_id: &str,
        source_query: &str,
    ) -> CatResult<Vec<GraphEdgeRow>> {
        let pattern = format!("%{source_query}%");
        let rows = sqlx::query(
            "SELECT e.id, e.source_id, e.target_id, e.edge_type, e.properties
             FROM graph_edges e
             JOIN analysis_versions v ON e.project_id = v.project_id AND e.version_id = v.id
             WHERE e.project_id = ? AND e.version_id = ? AND v.status = 'READY'
               AND e.edge_type = 'CALLS' AND e.source_id LIKE ?
             ORDER BY e.source_id",
        )
        .bind(project_id)
        .bind(version_id)
        .bind(pattern)
        .fetch_all(&self.pool)
        .await
        .map_err(db)?;
        Ok(rows
            .into_iter()
            .map(|row| GraphEdgeRow {
                id: row.try_get(0).unwrap_or_default(),
                source_id: row.try_get(1).unwrap_or_default(),
                target_id: row.try_get(2).unwrap_or_default(),
                edge_type: row.try_get(3).unwrap_or_default(),
                properties: row.try_get(4).unwrap_or_default(),
            })
            .collect())
    }

    pub async fn find_symbols(
        &self,
        project_id: &str,
        version_id: &str,
        query: &str,
    ) -> CatResult<Vec<SymbolRow>> {
        let pattern = format!("%{query}%");
        // 只读取 READY 版本，BUILDING/FAILED 版本对查询不可见
        let rows = sqlx::query(
            "SELECT s.symbol_type, s.qualified_name, s.signature, s.file_path, s.start_line, s.end_line
             FROM symbols s
             JOIN analysis_versions v ON s.project_id = v.project_id AND s.version_id = v.id
             WHERE s.project_id = ? AND s.version_id = ? AND v.status = 'READY' AND s.qualified_name LIKE ?
             ORDER BY s.qualified_name",
        )
        .bind(project_id)
        .bind(version_id)
        .bind(pattern)
        .fetch_all(&self.pool)
        .await
        .map_err(db)?;
        Ok(rows
            .into_iter()
            .map(|row| SymbolRow {
                symbol_type: row.try_get(0).unwrap_or_default(),
                qualified_name: row.try_get(1).unwrap_or_default(),
                signature: row.try_get(2).unwrap_or_default(),
                file_path: row.try_get(3).unwrap_or_default(),
                start_line: row.try_get(4).unwrap_or(0),
                end_line: row.try_get(5).unwrap_or(0),
            })
            .collect())
    }
}

/// 符号查询结果行：与具体数据库解耦的领域类型。
#[derive(Debug, Clone, serde::Serialize)]
pub struct SymbolRow {
    pub symbol_type: String,
    pub qualified_name: String,
    pub signature: String,
    pub file_path: String,
    pub start_line: i64,
    pub end_line: i64,
}

/// 图边行：与具体数据库解耦的领域类型。
#[derive(Debug, Clone, serde::Serialize)]
pub struct GraphEdgeRow {
    pub id: String,
    pub source_id: String,
    pub target_id: String,
    pub edge_type: String,
    pub properties: Option<String>,
}

/// 存储后端统一接口：SQLite 与 MySQL 的 Repository 必须实现同一契约，
/// 分析引擎与 CLI 只依赖本接口，不直接依赖 SQL 方言。
#[async_trait::async_trait]
pub trait StorageBackend: Send + Sync {
    async fn upsert_project(&self, id: &str, name: &str, language: &str) -> CatResult<()>;
    async fn create_version(
        &self,
        id: &str,
        project_id: &str,
        revision: &str,
        base_revision: Option<&str>,
    ) -> CatResult<()>;
    async fn finish_version(&self, id: &str, status: &str) -> CatResult<()>;
    async fn save_program(
        &self,
        version_id: &str,
        program: &Program,
        status: &str,
    ) -> CatResult<()>;
    async fn find_symbols(
        &self,
        project_id: &str,
        version_id: &str,
        query: &str,
    ) -> CatResult<Vec<SymbolRow>>;
}

#[async_trait::async_trait]
impl StorageBackend for SqliteRepository {
    async fn upsert_project(&self, id: &str, name: &str, language: &str) -> CatResult<()> {
        SqliteRepository::upsert_project(self, id, name, language).await
    }

    async fn create_version(
        &self,
        id: &str,
        project_id: &str,
        revision: &str,
        base_revision: Option<&str>,
    ) -> CatResult<()> {
        SqliteRepository::create_version(self, id, project_id, revision, base_revision)
            .await
    }

    async fn finish_version(&self, id: &str, status: &str) -> CatResult<()> {
        SqliteRepository::finish_version(self, id, status).await
    }

    async fn save_program(
        &self,
        version_id: &str,
        program: &Program,
        status: &str,
    ) -> CatResult<()> {
        SqliteRepository::save_program(self, version_id, program, status).await
    }

    async fn find_symbols(
        &self,
        project_id: &str,
        version_id: &str,
        query: &str,
    ) -> CatResult<Vec<SymbolRow>> {
        SqliteRepository::find_symbols(self, project_id, version_id, query).await
    }
}

fn symbol_type_name(kind: &cat_ir::SymbolKind) -> &'static str {
    match kind {
        cat_ir::SymbolKind::Package => "package",
        cat_ir::SymbolKind::Class => "class",
        cat_ir::SymbolKind::Interface => "interface",
        cat_ir::SymbolKind::Enum => "enum",
        cat_ir::SymbolKind::Annotation => "annotation",
        cat_ir::SymbolKind::Record => "record",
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
