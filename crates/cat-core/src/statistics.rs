//! 扫描统计与分析状态（V0.2：扫描完整性修复）。
//!
//! 分析结果不得把部分失败标记为完整，避免 AI 诊断系统误信调用图完整。

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum AnalysisStatus {
    /// 所有文件成功解析。
    Completed,
    /// 部分文件失败，但存在有效结果。
    Partial,
    /// 关键阶段失败，无法形成有效索引。
    Failed,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScanStatistics {
    pub discovered_files: usize,
    pub parsed_files: usize,
    pub failed_files: usize,
    pub skipped_files: usize,
}

impl ScanStatistics {
    /// 状态判断：全部成功 → COMPLETED；有失败但有有效结果 → PARTIAL；无有效结果 → FAILED。
    pub fn status(&self) -> AnalysisStatus {
        if self.failed_files == 0 && self.skipped_files == 0 {
            AnalysisStatus::Completed
        } else if self.parsed_files > 0 {
            AnalysisStatus::Partial
        } else {
            AnalysisStatus::Failed
        }
    }
}
