//! MySQL Repository：StorageBackend 的 MySQL 实现（设计文档 13.1 节）。
//!
//! 与 SqliteRepository 使用同一套表结构（13.2 节）与同一契约；
//! 连接串来自配置（建议将密码放在环境变量中，不写入版本库）。

use crate::{
    GraphEdgeRow, ProjectRow, ProjectStatus, StorageBackend, SymbolRow, TypeDependencyRow,
    VersionRow,
};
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
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS file_hashes (
                project_id VARCHAR(64) NOT NULL,
                version_id VARCHAR(64) NOT NULL,
                path VARCHAR(512) NOT NULL,
                content_hash VARCHAR(255) NOT NULL,
                PRIMARY KEY (project_id, version_id, path)
            ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4",
        )
        .execute(&self.pool)
        .await
        .map_err(db)?;
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS type_dependencies (
                project_id VARCHAR(64) NOT NULL,
                version_id VARCHAR(64) NOT NULL,
                source_type VARCHAR(255) NOT NULL,
                target_type VARCHAR(255) NOT NULL,
                relation_type VARCHAR(32) NOT NULL,
                source_file VARCHAR(512) NOT NULL,
                PRIMARY KEY (project_id, version_id, source_type, target_type, relation_type)
            ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4",
        )
        .execute(&self.pool)
        .await
        .map_err(db)?;
        // O59：analysis_status 与 publish 状态分离（旧库无此列时忽略错误）
        let _ = sqlx::query("ALTER TABLE analysis_versions ADD COLUMN analysis_status VARCHAR(32)")
            .execute(&self.pool)
            .await;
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

    /// O60：查询指定文件集合的符号行（增量扫描恢复未变更文件信息）。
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
                    row.try_get::<String, _>(0).unwrap_or_default(),
                    row.try_get::<String, _>(1).unwrap_or_default(),
                )
            })
            .collect())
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
                 ON DUPLICATE KEY UPDATE source_id = VALUES(source_id), target_id = VALUES(target_id), edge_type = VALUES(edge_type), properties = VALUES(properties)",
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

    /// 增量扫描：从基线版本复制符号。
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

    /// 增量扫描：从基线版本复制调用图边。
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

    /// 增量扫描：删除已变更文件对应的符号。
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

    /// 增量扫描（方法级失效）：删除指定方法键前缀的旧调用边。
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

    /// O48：基于类型名的精确失效（`{qn}#%` 与 `%.{qn}#%` 两种模式）。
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
                "SELECT qualified_name FROM symbols \
                 WHERE project_id = ? AND version_id = ? AND file_path = ? AND symbol_type = 'method'",
            )
            .bind(project_id)
            .bind(version_id)
            .bind(path)
            .fetch_all(&self.pool)
            .await
            .map_err(db)?;
            for row in rows {
                keys.push(row.try_get::<String, _>(0).unwrap_or_default());
            }
        }
        Ok(keys)
    }

    /// O47：保存类型依赖关系（INSERT ... ON DUPLICATE KEY UPDATE：同键幂等）。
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
                "INSERT INTO type_dependencies \
                 (project_id, version_id, source_type, target_type, relation_type, source_file) \
                 VALUES (?, ?, ?, ?, ?, ?) \
                 ON DUPLICATE KEY UPDATE source_file = VALUES(source_file)",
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
        tx.commit().await.map_err(db)
    }

    /// O47：复制基线版本的类型依赖（增量扫描）。
    pub async fn copy_type_dependencies(
        &self,
        project_id: &str,
        base_version_id: &str,
        new_version_id: &str,
    ) -> CatResult<u64> {
        let result = sqlx::query(
            "INSERT INTO type_dependencies \
             (project_id, version_id, source_type, target_type, relation_type, source_file) \
             SELECT project_id, ?, source_type, target_type, relation_type, source_file \
             FROM type_dependencies WHERE project_id = ? AND version_id = ? \
             ON DUPLICATE KEY UPDATE source_file = VALUES(source_file)",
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
        tx.commit().await.map_err(db)
    }

    /// 查询调用边（只读取 READY 版本，与 SqliteRepository 同一契约）。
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

    /// O59：原子发布版本——READY 状态与分析状态（COMPLETED/PARTIAL）同事务写入。
    pub async fn publish_version(&self, id: &str, analysis_status: &str) -> CatResult<()> {
        sqlx::query(
            "UPDATE analysis_versions SET status = 'READY', analysis_status = ? WHERE id = ?",
        )
        .bind(analysis_status)
        .bind(id)
        .execute(&self.pool)
        .await
        .map_err(db)?;
        Ok(())
    }

    /// O58：清理过期 BUILDING 版本（进程异常退出遗留），标记为 FAILED。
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

    /// 项目状态：版本列表与最新版本的符号/调用边计数。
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
