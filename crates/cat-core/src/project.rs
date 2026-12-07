//! 项目与版本模型。

use crate::ids::{ProjectId, Revision};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: ProjectId,
    pub name: String,
    pub language: String,
}

/// 分析版本快照：一次分析绑定唯一的 Git Revision。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalysisVersion {
    pub id: String,
    pub project_id: ProjectId,
    pub revision: Revision,
    pub base_revision: Option<Revision>,
    /// PENDING / RUNNING / COMPLETED / PARTIAL / FAILED
    pub status: String,
    pub created_at: String,
}

/// 分析完整性记录，结果消费方据此判断分析覆盖范围。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AnalysisCompleteness {
    pub complete: bool,
    pub unresolved_symbols: Vec<String>,
    pub missing_files: Vec<String>,
    pub truncated_paths: u64,
    pub budget_exceeded: bool,
    pub reasons: Vec<String>,
}
