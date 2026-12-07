//! Source Resolver 统一接口与数据模型（设计文档 3.3 节）。

use cat_core::CatResult;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceRequest {
    pub project_id: String,
    pub revision: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceFile {
    pub project_id: String,
    pub revision: String,
    pub path: String,
    pub content: String,
    /// "sha256:<hex>" 形式
    pub content_hash: String,
    pub size: u64,
}

/// 远程 Source Provider 预算（设计文档 3.7 节）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FetchBudget {
    pub batch_size: usize,
    pub max_files: usize,
    pub max_total_size: u64,
    pub max_file_size: u64,
    pub request_timeout_seconds: u64,
    pub retry_count: u32,
}

impl Default for FetchBudget {
    fn default() -> Self {
        Self {
            batch_size: 50,
            max_files: 500,
            max_total_size: 104_857_600,
            max_file_size: 5_242_880,
            request_timeout_seconds: 30,
            retry_count: 3,
        }
    }
}

#[async_trait::async_trait]
pub trait SourceResolver: Send + Sync {
    async fn resolve(&self, request: SourceRequest) -> CatResult<SourceFile>;

    async fn resolve_batch(
        &self,
        requests: Vec<SourceRequest>,
    ) -> CatResult<Vec<SourceFile>>;
}
