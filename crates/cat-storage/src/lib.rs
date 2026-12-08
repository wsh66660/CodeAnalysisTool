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

/// 类型依赖关系行：source_type 对 target_type 的 EXTENDS/IMPLEMENTS 依赖。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeDependencyRow {
    pub source_type: String,
    pub target_type: String,
    pub relation_type: String,
    pub source_file: String,
}

impl SqliteRepository {
    pub async fn connect(url: &str) -> CatResult<Self> {
        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .after_connect(|conn, _| {
                Box::pin(async move {
                    sqlx::query("PRAGMA foreign_keys = ON")
                        .execute(conn)
                        .await?;
                    Ok(())
                })
            })
            .connect_with(
                url.parse::<sqlx::sqlite::SqliteConnectOptions>()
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
        sqlx::query("CREATE INDEX IF NOT EXISTS idx_symbols_qname ON symbols (qualified_name)")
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
            "CREATE TABLE IF NOT EXISTS type_dependencies (
                project_id TEXT NOT NULL,
                version_id TEXT NOT NULL,
                source_type TEXT NOT NULL,
                target_type TEXT NOT NULL,
                relation_type TEXT NOT NULL,
                source_file TEXT NOT NULL,
                PRIMARY KEY (project_id, version_id, source_type, target_type, relation_type)
            )",
        )
        .execute(&self.pool)
        .await
        .map_err(db)?;
        // O59：analysis_status（COMPLETED/PARTIAL/FAILED）与 publish 状态（READY）分离。
        // 旧库无此列，ALTER 已存在列时忽略错误（let _ 丢弃 Result）。
        let _ = sqlx::query("ALTER TABLE analysis_versions ADD COLUMN analysis_status TEXT")
            .execute(&self.pool)
            .await;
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

    pub async fn upsert_project(&self, id: &str, name: &str, language: &str) -> CatResult<()> {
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

    /// 项目列表：每个项目的版本数与最新版本状态。
    pub async fn list_projects(&self) -> CatResult<Vec<ProjectRow>> {
        let rows = sqlx::query(
            "SELECT p.id, p.name, p.language, \
                    (SELECT COUNT(*) FROM analysis_versions v WHERE v.project_id = p.id) AS versions, \
                    (SELECT v.status FROM analysis_versions v WHERE v.project_id = p.id \
                     ORDER BY v.created_at DESC LIMIT 1) AS latest_status \
             FROM projects p ORDER BY p.id",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(db)?;
        Ok(rows
            .into_iter()
            .map(|row| ProjectRow {
                id: row.try_get(0).unwrap_or_default(),
                name: row.try_get(1).unwrap_or_default(),
                language: row.try_get(2).unwrap_or_default(),
                versions: row.try_get(3).unwrap_or(0),
                latest_status: row.try_get(4).unwrap_or_default(),
            })
            .collect())
    }

    /// 项目状态：全部版本列表（倒序）+ 最新版本的符号数与调用边数。
    pub async fn project_status(&self, project_id: &str) -> CatResult<ProjectStatus> {
        let versions = sqlx::query(
            "SELECT id, revision, status, created_at FROM analysis_versions \
             WHERE project_id = ? ORDER BY created_at DESC",
        )
        .bind(project_id)
        .fetch_all(&self.pool)
        .await
        .map_err(db)?;
        let version_rows: Vec<VersionRow> = versions
            .into_iter()
            .map(|row| VersionRow {
                id: row.try_get(0).unwrap_or_default(),
                revision: row.try_get(1).unwrap_or_default(),
                status: row.try_get(2).unwrap_or_default(),
                created_at: row.try_get(3).unwrap_or_default(),
            })
            .collect();

        let latest = version_rows.first().cloned();
        let (symbol_count, edge_count) = match latest.as_ref() {
            Some(v) => {
                let symbols: i64 = sqlx::query(
                    "SELECT COUNT(*) FROM symbols WHERE project_id = ? AND version_id = ?",
                )
                .bind(project_id)
                .bind(&v.id)
                .fetch_one(&self.pool)
                .await
                .map_err(db)?
                .try_get(0)
                .unwrap_or(0);
                let edges: i64 = sqlx::query(
                    "SELECT COUNT(*) FROM graph_edges WHERE project_id = ? AND version_id = ?",
                )
                .bind(project_id)
                .bind(&v.id)
                .fetch_one(&self.pool)
                .await
                .map_err(db)?
                .try_get(0)
                .unwrap_or(0);
                (symbols, edges)
            }
            None => (0, 0),
        };

        Ok(ProjectStatus {
            project_id: project_id.to_string(),
            versions: version_rows,
            latest_symbols: symbol_count,
            latest_call_edges: edge_count,
        })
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

    /// 持久化版本内文件哈希（file_hashes 表，供增量扫描对比）。
    pub async fn save_file_hashes(
        &self,
        project_id: &str,
        version_id: &str,
        hashes: &[(String, String)],
    ) -> CatResult<()> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| CatError::Storage(e.to_string()))?;
        sqlx::query("DELETE FROM file_hashes WHERE project_id = ? AND version_id = ?")
            .bind(project_id)
            .bind(version_id)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        for (path, hash) in hashes {
            sqlx::query(
                "INSERT INTO file_hashes (project_id, version_id, path, content_hash) VALUES (?, ?, ?, ?)",
            )
            .bind(project_id)
            .bind(version_id)
            .bind(path)
            .bind(hash)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        }
        tx.commit().await.map_err(db)
    }

    /// 读取某版本的全部文件哈希。
    pub async fn get_file_hashes(
        &self,
        project_id: &str,
        version_id: &str,
    ) -> CatResult<Vec<(String, String)>> {
        let rows = sqlx::query(
            "SELECT path, content_hash FROM file_hashes WHERE project_id = ? AND version_id = ?",
        )
        .bind(project_id)
        .bind(version_id)
        .fetch_all(&self.pool)
        .await
        .map_err(db)?;
        Ok(rows
            .into_iter()
            .map(|row| {
                (
                    row.try_get(0).unwrap_or_default(),
                    row.try_get(1).unwrap_or_default(),
                )
            })
            .collect())
    }

    /// 增量扫描：把基线版本的符号复制到新版本（未变更文件直接复用）。
    pub async fn copy_symbols(
        &self,
        project_id: &str,
        base_version_id: &str,
        new_version_id: &str,
    ) -> CatResult<u64> {
        let result = sqlx::query(
            "INSERT INTO symbols (id, project_id, version_id, symbol_type, qualified_name, signature, file_path, start_line, end_line) \
             SELECT id, project_id, ?, symbol_type, qualified_name, signature, file_path, start_line, end_line \
             FROM symbols WHERE project_id = ? AND version_id = ?",
        )
        .bind(new_version_id)
        .bind(project_id)
        .bind(base_version_id)
        .execute(&self.pool)
        .await
        .map_err(db)?;
        Ok(result.rows_affected())
    }

    /// 增量扫描：删除已变更/已删除文件的符号（文件级失效）。
    pub async fn delete_symbols_for_files(
        &self,
        project_id: &str,
        version_id: &str,
        paths: &[String],
    ) -> CatResult<()> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| CatError::Storage(e.to_string()))?;
        for path in paths {
            sqlx::query(
                "DELETE FROM symbols WHERE project_id = ? AND version_id = ? AND file_path = ?",
            )
            .bind(project_id)
            .bind(version_id)
            .bind(path)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        }
        tx.commit().await.map_err(db)
    }

    /// 增量扫描：把基线版本的调用图边复制到新版本。
    pub async fn copy_graph_edges(
        &self,
        project_id: &str,
        base_version_id: &str,
        new_version_id: &str,
    ) -> CatResult<u64> {
        let result = sqlx::query(
            "INSERT INTO graph_edges (id, project_id, version_id, source_id, target_id, edge_type, properties) \
             SELECT id, project_id, ?, source_id, target_id, edge_type, properties \
             FROM graph_edges WHERE project_id = ? AND version_id = ?",
        )
        .bind(new_version_id)
        .bind(project_id)
        .bind(base_version_id)
        .execute(&self.pool)
        .await
        .map_err(db)?;
        Ok(result.rows_affected())
    }

    /// 增量扫描：追加新解析出的调用图边（不清空既有边）。
    pub async fn append_graph_edges(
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
        for edge in edges {
            sqlx::query(
                "INSERT INTO graph_edges (id, project_id, version_id, source_id, target_id, edge_type, properties) \
                 VALUES (?, ?, ?, ?, ?, ?, ?) \
                 ON CONFLICT(project_id, version_id, id) DO UPDATE SET \
                    source_id = excluded.source_id, \
                    target_id = excluded.target_id, \
                    edge_type = excluded.edge_type, \
                    properties = excluded.properties",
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

    /// O59：原子发布版本——READY 状态与分析状态（COMPLETED/PARTIAL）同事务写入。
    pub async fn publish_version(&self, id: &str, analysis_status: &str) -> CatResult<()> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| CatError::Storage(e.to_string()))?;
        sqlx::query(
            "UPDATE analysis_versions SET status = 'READY', analysis_status = ? WHERE id = ?",
        )
        .bind(analysis_status)
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
        tx.commit()
            .await
            .map_err(|e| CatError::Storage(e.to_string()))
    }

    /// O58：清理过期 BUILDING 版本（进程异常退出遗留），标记为 FAILED。
    /// 当前正在写入的版本（current_version_id）不受影响。
    pub async fn mark_stale_building_failed(
        &self,
        project_id: &str,
        current_version_id: &str,
    ) -> CatResult<u64> {
        let result = sqlx::query(
            "UPDATE analysis_versions SET status = 'FAILED', analysis_status = 'FAILED' \
             WHERE project_id = ? AND status = 'BUILDING' AND id != ?",
        )
        .bind(project_id)
        .bind(current_version_id)
        .execute(&self.pool)
        .await
        .map_err(db)?;
        Ok(result.rows_affected())
    }

    /// O60：查询指定文件集合的符号行（symbol_type, qualified_name, signature, file_path），
    /// 用于增量扫描从基线恢复未变更文件的类型、方法与字段信息。
    pub async fn get_symbols_for_files(
        &self,
        project_id: &str,
        version_id: &str,
        paths: &[String],
    ) -> CatResult<Vec<(String, String, Option<String>, String, i64, i64)>> {
        let mut rows_out = Vec::new();
        for path in paths {
            let rows = sqlx::query(
                "SELECT symbol_type, qualified_name, signature, file_path, start_line, end_line FROM symbols \
                 WHERE project_id = ? AND version_id = ? AND file_path = ?",
            )
            .bind(project_id)
            .bind(version_id)
            .bind(path)
            .fetch_all(&self.pool)
            .await
            .map_err(db)?;
            for row in rows {
                rows_out.push((
                    row.try_get(0).unwrap_or_default(),
                    row.try_get(1).unwrap_or_default(),
                    row.try_get(2).unwrap_or_default(),
                    row.try_get(3).unwrap_or_default(),
                    row.try_get(4).unwrap_or_default(),
                    row.try_get(5).unwrap_or_default(),
                ));
            }
        }
        Ok(rows_out)
    }

    /// O47：保存类型依赖关系（INSERT OR REPLACE：同键幂等）。
    pub async fn save_type_dependencies(
        &self,
        project_id: &str,
        version_id: &str,
        rows: &[TypeDependencyRow],
    ) -> CatResult<()> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| CatError::Storage(e.to_string()))?;
        for row in rows {
            sqlx::query(
                "INSERT OR REPLACE INTO type_dependencies \
                 (project_id, version_id, source_type, target_type, relation_type, source_file) \
                 VALUES (?, ?, ?, ?, ?, ?)",
            )
            .bind(project_id)
            .bind(version_id)
            .bind(&row.source_type)
            .bind(&row.target_type)
            .bind(&row.relation_type)
            .bind(&row.source_file)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        }
        tx.commit()
            .await
            .map_err(|e| CatError::Storage(e.to_string()))
    }

    /// O47：复制基线版本的类型依赖（增量扫描）。
    pub async fn copy_type_dependencies(
        &self,
        project_id: &str,
        base_version_id: &str,
        new_version_id: &str,
    ) -> CatResult<u64> {
        let result = sqlx::query(
            "INSERT OR REPLACE INTO type_dependencies \
             (project_id, version_id, source_type, target_type, relation_type, source_file) \
             SELECT project_id, ?, source_type, target_type, relation_type, source_file \
             FROM type_dependencies WHERE project_id = ? AND version_id = ?",
        )
        .bind(new_version_id)
        .bind(project_id)
        .bind(base_version_id)
        .execute(&self.pool)
        .await
        .map_err(db)?;
        Ok(result.rows_affected())
    }

    /// O47：查询指定文件集合的类型依赖（失效闭包：文件删除后仍可查其历史依赖）。
    pub async fn get_type_dependencies_for_files(
        &self,
        project_id: &str,
        version_id: &str,
        paths: &[String],
    ) -> CatResult<Vec<TypeDependencyRow>> {
        let mut rows_out = Vec::new();
        for path in paths {
            let rows = sqlx::query(
                "SELECT source_type, target_type, relation_type, source_file \
                 FROM type_dependencies \
                 WHERE project_id = ? AND version_id = ? AND source_file = ?",
            )
            .bind(project_id)
            .bind(version_id)
            .bind(path)
            .fetch_all(&self.pool)
            .await
            .map_err(db)?;
            for row in rows {
                rows_out.push(TypeDependencyRow {
                    source_type: row.try_get(0).unwrap_or_default(),
                    target_type: row.try_get(1).unwrap_or_default(),
                    relation_type: row.try_get(2).unwrap_or_default(),
                    source_file: row.try_get(3).unwrap_or_default(),
                });
            }
        }
        Ok(rows_out)
    }

    /// O47：删除指定文件集合的类型依赖（增量失效）。
    pub async fn delete_type_dependencies_for_files(
        &self,
        project_id: &str,
        version_id: &str,
        paths: &[String],
    ) -> CatResult<()> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| CatError::Storage(e.to_string()))?;
        for path in paths {
            sqlx::query(
                "DELETE FROM type_dependencies \
                 WHERE project_id = ? AND version_id = ? AND source_file = ?",
            )
            .bind(project_id)
            .bind(version_id)
            .bind(path)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        }
        tx.commit()
            .await
            .map_err(|e| CatError::Storage(e.to_string()))
    }

    /// O48：基于类型名的精确失效。`{qn}#%` 匹配默认包全限定名，
    /// `%.{qn}#%` 匹配任意包前缀下的同名类型（target_id/source_id 均检查）。
    /// 替代简单类名模糊匹配，避免同名类误删。
    pub async fn delete_edges_for_types(
        &self,
        project_id: &str,
        version_id: &str,
        type_qnames: &[String],
    ) -> CatResult<()> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| CatError::Storage(e.to_string()))?;
        for qn in type_qnames {
            sqlx::query(
                "DELETE FROM graph_edges \
                 WHERE project_id = ? AND version_id = ? \
                 AND (target_id LIKE ? OR source_id LIKE ? \
                      OR target_id LIKE ? OR source_id LIKE ?)",
            )
            .bind(project_id)
            .bind(version_id)
            .bind(format!("{qn}#%"))
            .bind(format!("{qn}#%"))
            .bind(format!("%.{qn}#%"))
            .bind(format!("%.{qn}#%"))
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        }
        tx.commit()
            .await
            .map_err(|e| CatError::Storage(e.to_string()))
    }

    /// 增量扫描：删除已变更文件对应类的旧调用边（按类简单名匹配边端点）。
    pub async fn delete_edges_for_stems(
        &self,
        project_id: &str,
        version_id: &str,
        stems: &[String],
    ) -> CatResult<()> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| CatError::Storage(e.to_string()))?;
        for stem in stems {
            let pattern = format!("%{stem}#%");
            sqlx::query(
                "DELETE FROM graph_edges WHERE project_id = ? AND version_id = ? \
                 AND (source_id LIKE ? OR target_id LIKE ?)",
            )
            .bind(project_id)
            .bind(version_id)
            .bind(&pattern)
            .bind(&pattern)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        }
        tx.commit().await.map_err(db)
    }

    /// 增量扫描（方法级失效）：删除指定方法键前缀的旧调用边。
    ///
    /// 方法键形如 `com.demo.A#f(int)@hash`，前缀用 `canonical@`
    /// 匹配同一方法的不同内容哈希版本。
    pub async fn delete_edges_for_method_prefixes(
        &self,
        project_id: &str,
        version_id: &str,
        method_prefixes: &[String],
    ) -> CatResult<()> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| CatError::Storage(e.to_string()))?;
        for prefix in method_prefixes {
            let pattern = format!("{prefix}@%");
            sqlx::query(
                "DELETE FROM graph_edges WHERE project_id = ? AND version_id = ? \
                 AND (source_id LIKE ? OR target_id LIKE ?)",
            )
            .bind(project_id)
            .bind(version_id)
            .bind(&pattern)
            .bind(&pattern)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        }
        tx.commit().await.map_err(db)
    }

    /// 查询某版本中指定文件的方法键（canonical@hash 形式的 qualified_name）。
    pub async fn get_method_keys_for_files(
        &self,
        project_id: &str,
        version_id: &str,
        paths: &[String],
    ) -> CatResult<Vec<String>> {
        let mut keys = Vec::new();
        for path in paths {
            let rows = sqlx::query(
                "SELECT DISTINCT qualified_name FROM symbols \
                 WHERE project_id = ? AND version_id = ? AND file_path = ?",
            )
            .bind(project_id)
            .bind(version_id)
            .bind(path)
            .fetch_all(&self.pool)
            .await
            .map_err(db)?;
            for row in rows {
                let q: String = row.try_get(0).unwrap_or_default();
                // 只取方法/构造器符号（含参数列表）
                if q.contains('#') || q.contains('(') {
                    keys.push(q);
                }
            }
        }
        Ok(keys)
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
        // LIMIT 防止大型项目下 LIKE '%..%' 全表扫返回海量行
        let rows = sqlx::query(
            "SELECT s.symbol_type, s.qualified_name, s.signature, s.file_path, s.start_line, s.end_line
             FROM symbols s
             JOIN analysis_versions v ON s.project_id = v.project_id AND s.version_id = v.id
             WHERE s.project_id = ? AND s.version_id = ? AND v.status = 'READY' AND s.qualified_name LIKE ?
             ORDER BY s.qualified_name
             LIMIT 1000",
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

/// 项目行：project list 输出。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ProjectRow {
    pub id: String,
    pub name: String,
    pub language: String,
    pub versions: i64,
    pub latest_status: String,
}

/// 版本行：project status 输出。
#[derive(Debug, Clone, serde::Serialize)]
pub struct VersionRow {
    pub id: String,
    pub revision: String,
    pub status: String,
    pub created_at: String,
}

/// 项目状态：版本列表 + 最新版本统计。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ProjectStatus {
    pub project_id: String,
    pub versions: Vec<VersionRow>,
    pub latest_symbols: i64,
    pub latest_call_edges: i64,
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
        SqliteRepository::create_version(self, id, project_id, revision, base_revision).await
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

/// 数据库配置：`mysql://` 前缀选择 MySQL，其余视为 SQLite 路径。
pub enum DatabaseConfig {
    Sqlite { url: String },
    Mysql { url: String },
}

/// 统一存储句柄：CLI 与分析引擎只依赖本枚举，不直接依赖具体 Repository。
pub enum StorageHandle {
    Sqlite(SqliteRepository),
    Mysql(MysqlRepository),
}

impl DatabaseConfig {
    pub fn parse(db: &str) -> Self {
        if db.starts_with("mysql://") {
            Self::Mysql {
                url: db.to_string(),
            }
        } else {
            Self::Sqlite {
                url: db.to_string(),
            }
        }
    }

    pub async fn connect(&self) -> CatResult<StorageHandle> {
        match self {
            DatabaseConfig::Sqlite { url } => Ok(StorageHandle::Sqlite(
                SqliteRepository::connect_path(url).await?,
            )),
            DatabaseConfig::Mysql { url } => {
                Ok(StorageHandle::Mysql(MysqlRepository::connect(url).await?))
            }
        }
    }
}

/// O50：统一分发到具体后端——SQLite 与 MySQL 实现同名方法。
macro_rules! delegate {
    ($self:expr, $method:ident ( $($arg:expr),* ), $feature:literal) => {
        match $self {
            StorageHandle::Sqlite(repo) => repo.$method($($arg),*).await,
            StorageHandle::Mysql(repo) => repo.$method($($arg),*).await,
        }
    };
}

impl StorageHandle {
    pub async fn upsert_project(&self, id: &str, name: &str, language: &str) -> CatResult<()> {
        delegate!(self, upsert_project(id, name, language), "upsert_project")
    }

    pub async fn create_version(
        &self,
        id: &str,
        project_id: &str,
        revision: &str,
        base_revision: Option<&str>,
    ) -> CatResult<()> {
        delegate!(
            self,
            create_version(id, project_id, revision, base_revision),
            "create_version"
        )
    }

    pub async fn save_program(
        &self,
        version_id: &str,
        program: &Program,
        status: &str,
    ) -> CatResult<()> {
        delegate!(
            self,
            save_program(version_id, program, status),
            "save_program"
        )
    }

    pub async fn finish_version(&self, id: &str, status: &str) -> CatResult<()> {
        delegate!(self, finish_version(id, status), "finish_version")
    }

    pub async fn list_projects(&self) -> CatResult<Vec<ProjectRow>> {
        delegate!(self, list_projects(), "list_projects")
    }

    pub async fn project_status(&self, project_id: &str) -> CatResult<ProjectStatus> {
        delegate!(self, project_status(project_id), "project_status")
    }

    pub async fn save_file_hashes(
        &self,
        project_id: &str,
        version_id: &str,
        hash_pairs: &[(String, String)],
    ) -> CatResult<()> {
        delegate!(
            self,
            save_file_hashes(project_id, version_id, hash_pairs),
            "save_file_hashes"
        )
    }

    pub async fn get_file_hashes(
        &self,
        project_id: &str,
        version_id: &str,
    ) -> CatResult<Vec<(String, String)>> {
        delegate!(
            self,
            get_file_hashes(project_id, version_id),
            "get_file_hashes"
        )
    }

    pub async fn find_symbols(
        &self,
        project_id: &str,
        version_id: &str,
        query: &str,
    ) -> CatResult<Vec<SymbolRow>> {
        delegate!(
            self,
            find_symbols(project_id, version_id, query),
            "find_symbols"
        )
    }

    pub async fn find_call_edges(
        &self,
        project_id: &str,
        version_id: &str,
        source_query: &str,
    ) -> CatResult<Vec<GraphEdgeRow>> {
        delegate!(
            self,
            find_call_edges(project_id, version_id, source_query),
            "find_call_edges"
        )
    }

    pub async fn copy_symbols(
        &self,
        project_id: &str,
        base_version_id: &str,
        new_version_id: &str,
    ) -> CatResult<u64> {
        delegate!(
            self,
            copy_symbols(project_id, base_version_id, new_version_id),
            "copy_symbols"
        )
    }

    pub async fn copy_graph_edges(
        &self,
        project_id: &str,
        base_version_id: &str,
        new_version_id: &str,
    ) -> CatResult<u64> {
        delegate!(
            self,
            copy_graph_edges(project_id, base_version_id, new_version_id),
            "copy_graph_edges"
        )
    }

    pub async fn save_type_dependencies(
        &self,
        project_id: &str,
        version_id: &str,
        rows: &[TypeDependencyRow],
    ) -> CatResult<()> {
        delegate!(
            self,
            save_type_dependencies(project_id, version_id, rows),
            "save_type_dependencies"
        )
    }

    pub async fn copy_type_dependencies(
        &self,
        project_id: &str,
        base_version_id: &str,
        new_version_id: &str,
    ) -> CatResult<u64> {
        delegate!(
            self,
            copy_type_dependencies(project_id, base_version_id, new_version_id),
            "copy_type_dependencies"
        )
    }

    pub async fn get_type_dependencies_for_files(
        &self,
        project_id: &str,
        version_id: &str,
        paths: &[String],
    ) -> CatResult<Vec<TypeDependencyRow>> {
        delegate!(
            self,
            get_type_dependencies_for_files(project_id, version_id, paths),
            "get_type_dependencies_for_files"
        )
    }

    pub async fn delete_type_dependencies_for_files(
        &self,
        project_id: &str,
        version_id: &str,
        paths: &[String],
    ) -> CatResult<()> {
        delegate!(
            self,
            delete_type_dependencies_for_files(project_id, version_id, paths),
            "delete_type_dependencies_for_files"
        )
    }

    pub async fn delete_edges_for_types(
        &self,
        project_id: &str,
        version_id: &str,
        type_qnames: &[String],
    ) -> CatResult<()> {
        delegate!(
            self,
            delete_edges_for_types(project_id, version_id, type_qnames),
            "delete_edges_for_types"
        )
    }

    /// O60：查询指定文件集合的符号行（增量扫描恢复未变更文件信息）。
    pub async fn get_symbols_for_files(
        &self,
        project_id: &str,
        version_id: &str,
        paths: &[String],
    ) -> CatResult<Vec<(String, String, Option<String>, String, i64, i64)>> {
        delegate!(
            self,
            get_symbols_for_files(project_id, version_id, paths),
            "get_symbols_for_files"
        )
    }

    /// O59：原子发布版本——READY 状态与分析状态同事务写入。
    pub async fn publish_version(&self, id: &str, analysis_status: &str) -> CatResult<()> {
        match self {
            StorageHandle::Sqlite(repo) => repo.publish_version(id, analysis_status).await,
            StorageHandle::Mysql(repo) => repo.publish_version(id, analysis_status).await,
        }
    }

    /// O58：清理过期 BUILDING 版本（进程异常退出遗留）。
    pub async fn mark_stale_building_failed(
        &self,
        project_id: &str,
        current_version_id: &str,
    ) -> CatResult<u64> {
        match self {
            StorageHandle::Sqlite(repo) => {
                repo.mark_stale_building_failed(project_id, current_version_id)
                    .await
            }
            StorageHandle::Mysql(repo) => {
                repo.mark_stale_building_failed(project_id, current_version_id)
                    .await
            }
        }
    }

    pub async fn delete_symbols_for_files(
        &self,
        project_id: &str,
        version_id: &str,
        paths: &[String],
    ) -> CatResult<()> {
        delegate!(
            self,
            delete_symbols_for_files(project_id, version_id, paths),
            "delete_symbols_for_files"
        )
    }

    pub async fn delete_edges_for_stems(
        &self,
        project_id: &str,
        version_id: &str,
        stems: &[String],
    ) -> CatResult<()> {
        delegate!(
            self,
            delete_edges_for_stems(project_id, version_id, stems),
            "delete_edges_for_stems"
        )
    }

    pub async fn delete_edges_for_method_prefixes(
        &self,
        project_id: &str,
        version_id: &str,
        method_prefixes: &[String],
    ) -> CatResult<()> {
        delegate!(
            self,
            delete_edges_for_method_prefixes(project_id, version_id, method_prefixes),
            "delete_edges_for_method_prefixes"
        )
    }

    pub async fn get_method_keys_for_files(
        &self,
        project_id: &str,
        version_id: &str,
        paths: &[String],
    ) -> CatResult<Vec<String>> {
        delegate!(
            self,
            get_method_keys_for_files(project_id, version_id, paths),
            "get_method_keys_for_files"
        )
    }

    pub async fn save_graph_edges(
        &self,
        project_id: &str,
        version_id: &str,
        edges: &[GraphEdgeRow],
    ) -> CatResult<()> {
        match self {
            StorageHandle::Sqlite(repo) => {
                repo.save_graph_edges(project_id, version_id, edges).await
            }
            StorageHandle::Mysql(repo) => {
                MysqlRepository::save_graph_edges(repo, project_id, version_id, edges).await
            }
        }
    }

    pub async fn append_graph_edges(
        &self,
        project_id: &str,
        version_id: &str,
        edges: &[GraphEdgeRow],
    ) -> CatResult<()> {
        delegate!(
            self,
            append_graph_edges(project_id, version_id, edges),
            "append_graph_edges"
        )
    }
}
