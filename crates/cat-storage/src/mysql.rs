//! MySQL Repository：StorageBackend 的 MySQL 实现（设计文档 13.1 节）。
//!
//! 与 SqliteRepository 使用同一套表结构（13.2 节）与同一契约；
//! 连接串来自配置（建议将密码放在环境变量中，不写入版本库）。

use crate::{GraphEdgeRow, StorageBackend, SymbolRow};
use cat_core::{CatError, CatResult};
use cat_ir::Program;
use sqlx::mysql::{MySqlPool, MySqlPoolOptions};
use sqlx::Row;

pub struct MysqlRepository {
    pool: MySqlPool,
}

impl MysqlRepository {
    pub async fn connect(url: &str) -> CatResult<Self> {
        let pool = MySqlPoolOptions::new()
            .max_connections(10)
            .connect(url)
            .await
            .map_err(|e| CatError::Storage(e.to_string()))?;
        let repo = Self { pool };
        repo.migrate().await?;
        Ok(repo)
    }

    async fn migrate(&self) -> CatResult<()> {
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS projects (
                id VARCHAR(64) PRIMARY KEY,
                name VARCHAR(255) NOT NULL,
                language VARCHAR(32) NOT NULL,
                created_at VARCHAR(64) NOT NULL
            ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4",
        )
        .execute(&self.pool)
        .await
        .map_err(db)?;
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS analysis_versions (
                id VARCHAR(64) PRIMARY KEY,
                project_id VARCHAR(64) NOT NULL,
                revision VARCHAR(64) NOT NULL,
                base_revision VARCHAR(64) NULL,
                status VARCHAR(16) NOT NULL,
                created_at VARCHAR(64) NOT NULL
            ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4",
        )
        .execute(&self.pool)
        .await
        .map_err(db)?;
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS symbols (
                id VARCHAR(255) NOT NULL,
                project_id VARCHAR(64) NOT NULL,
                version_id VARCHAR(64) NOT NULL,
                symbol_type VARCHAR(32) NOT NULL,
                qualified_name TEXT NOT NULL,
                signature TEXT NULL,
                file_path TEXT NOT NULL,
                start_line BIGINT NOT NULL,
                end_line BIGINT NOT NULL,
                UNIQUE KEY uq_symbols_version_id (project_id, version_id, id)
            ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4",
        )
        .execute(&self.pool)
        .await
        .map_err(db)?;
        // MySQL 不支持 CREATE INDEX IF NOT EXISTS：先查 information_schema 再决定是否创建
        let index_exists: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM information_schema.statistics \
             WHERE table_schema = DATABASE() \
             AND table_name = 'symbols' AND index_name = 'idx_symbols_qname'",
        )
        .fetch_one(&self.pool)
        .await
        .map_err(db)?;
        if index_exists == 0 {
            sqlx::query("CREATE INDEX idx_symbols_qname ON symbols (qualified_name(191))")
                .execute(&self.pool)
                .await
                .map_err(db)?;
        }
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS graph_edges (
                id VARCHAR(255) NOT NULL,
                project_id VARCHAR(64) NOT NULL,
                version_id VARCHAR(64) NOT NULL,
                source_id VARCHAR(255) NOT NULL,
                target_id VARCHAR(255) NOT NULL,
                edge_type VARCHAR(32) NOT NULL,
                properties TEXT NULL,
                PRIMARY KEY (project_id, version_id, id)
            ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4",
        )
        .execute(&self.pool)
        .await
        .map_err(db)?;
        Ok(())
    }
}

#[async_trait::async_trait]
impl StorageBackend for MysqlRepository {
    async fn upsert_project(&self, id: &str, name: &str, language: &str) -> CatResult<()> {
        sqlx::query(
            "INSERT INTO projects (id, name, language, created_at) VALUES (?, ?, ?, ?) \
             ON DUPLICATE KEY UPDATE name = VALUES(name), language = VALUES(language)",
        )
        .bind(id)
        .bind(name)
        .bind(language)
        .bind(now())
        .execute(&self.pool)
        .await
        .map_err(db)?;
        Ok(())
    }

    async fn create_version(
        &self,
        id: &str,
        project_id: &str,
        revision: &str,
        base_revision: Option<&str>,
    ) -> CatResult<()> {
        sqlx::query(
            "INSERT INTO analysis_versions (id, project_id, revision, base_revision, status, created_at) \
             VALUES (?, ?, ?, ?, ?, ?)",
        )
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

    async fn finish_version(&self, id: &str, status: &str) -> CatResult<()> {
        sqlx::query("UPDATE analysis_versions SET status = ? WHERE id = ?")
            .bind(status)
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(db)?;
        Ok(())
    }

    async fn save_program(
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
                "INSERT INTO symbols (id, project_id, version_id, symbol_type, qualified_name, signature, file_path, start_line, end_line) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?) \
                 ON DUPLICATE KEY UPDATE \
                    symbol_type = VALUES(symbol_type), \
                    qualified_name = VALUES(qualified_name), \
                    signature = VALUES(signature), \
                    file_path = VALUES(file_path), \
                    start_line = VALUES(start_line), \
                    end_line = VALUES(end_line)",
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
        sqlx::query("UPDATE analysis_versions SET status = ? WHERE id = ?")
            .bind(status)
            .bind(version_id)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        tx.commit().await.map_err(db)
    }

    async fn find_symbols(
        &self,
        project_id: &str,
        version_id: &str,
        query: &str,
    ) -> CatResult<Vec<SymbolRow>> {
        let pattern = format!("%{query}%");
        let rows = sqlx::query(
            "SELECT s.symbol_type, s.qualified_name, s.signature, s.file_path, s.start_line, s.end_line \
             FROM symbols s \
             JOIN analysis_versions v ON s.project_id = v.project_id AND s.version_id = v.id \
             WHERE s.project_id = ? AND s.version_id = ? AND v.status = 'READY' AND s.qualified_name LIKE ? \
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

impl MysqlRepository {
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
                "INSERT INTO graph_edges (id, project_id, version_id, source_id, target_id, edge_type, properties) \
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

fn db(e: sqlx::Error) -> CatError {
    CatError::Storage(e.to_string())
}
