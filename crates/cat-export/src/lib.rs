//! 结果导出：JSON 与 SARIF（设计文档第十七章 17.3 节）。
//!
//! SARIF（Static Analysis Results Interchange Format）是 OASIS 标准，
//! AI 诊断系统与 CI 平台可以直接消费。

use cat_core::CatResult;
use serde::{Deserialize, Serialize};

/// 一条诊断结果。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostic {
    pub rule_id: String,
    /// ERROR / WARNING / INFO
    pub severity: String,
    pub message: String,
    pub file_path: String,
    pub start_line: u32,
    pub end_line: u32,
    /// 分析传播路径等附加信息，JSON 字符串。
    #[serde(default)]
    pub trace: Option<String>,
}

/// SARIF 2.1.0 文档模型（只覆盖本工具用到的子集）。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SarifReport {
    #[serde(rename = "$schema")]
    schema: String,
    version: String,
    runs: Vec<SarifRun>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifRun {
    tool: SarifTool,
    results: Vec<SarifResult>,
}

#[derive(Debug, Serialize)]
struct SarifTool {
    driver: SarifDriver,
}

#[derive(Debug, Serialize)]
struct SarifDriver {
    name: String,
    version: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifResult {
    rule_id: String,
    level: String,
    message: SarifMessage,
    locations: Vec<SarifLocation>,
}

#[derive(Debug, Serialize)]
struct SarifMessage {
    text: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifLocation {
    physical_location: SarifPhysicalLocation,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifPhysicalLocation {
    artifact_location: SarifArtifact,
    region: SarifRegion,
}

#[derive(Debug, Serialize)]
struct SarifArtifact {
    uri: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifRegion {
    start_line: u32,
    end_line: u32,
}

/// 把严重级别映射为 SARIF level（warning/error/note）。
fn sarif_level(severity: &str) -> &str {
    match severity.to_ascii_uppercase().as_str() {
        "ERROR" => "error",
        "INFO" => "note",
        _ => "warning",
    }
}

/// 将诊断列表序列化为 SARIF 2.1.0 JSON 字符串。
pub fn to_sarif(diagnostics: &[Diagnostic]) -> CatResult<String> {
    let report = SarifReport {
        schema: "https://json.schemastore.org/sarif-2.1.0.json".to_string(),
        version: "2.1.0".to_string(),
        runs: vec![SarifRun {
            tool: SarifTool {
                driver: SarifDriver {
                    name: "code-analysis-tool".to_string(),
                    version: env!("CARGO_PKG_VERSION").to_string(),
                },
            },
            results: diagnostics
                .iter()
                .map(|d| SarifResult {
                    rule_id: d.rule_id.clone(),
                    level: sarif_level(&d.severity).to_string(),
                    message: SarifMessage {
                        text: d.message.clone(),
                    },
                    locations: vec![SarifLocation {
                        physical_location: SarifPhysicalLocation {
                            artifact_location: SarifArtifact {
                                uri: d.file_path.clone(),
                            },
                            region: SarifRegion {
                                start_line: d.start_line,
                                end_line: d.end_line,
                            },
                        },
                    }],
                })
                .collect(),
        }],
    };
    serde_json::to_string_pretty(&report)
        .map_err(|e| cat_core::CatError::Json(e.to_string()))
}

/// 将诊断列表序列化为普通 JSON 字符串。
pub fn to_json(diagnostics: &[Diagnostic]) -> CatResult<String> {
    serde_json::to_string_pretty(diagnostics)
        .map_err(|e| cat_core::CatError::Json(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sarif_output_is_valid_structure() {
        let diagnostics = vec![Diagnostic {
            rule_id: "SQL_INJECTION".into(),
            severity: "ERROR".into(),
            message: "用户输入传播到 SQL 执行".into(),
            file_path: "src/main/java/com/demo/UserController.java".into(),
            start_line: 42,
            end_line: 42,
            trace: None,
        }];
        let sarif = to_sarif(&diagnostics).unwrap();
        let value: serde_json::Value = serde_json::from_str(&sarif).unwrap();
        assert_eq!(value["version"], "2.1.0");
        assert_eq!(value["runs"][0]["results"][0]["ruleId"], "SQL_INJECTION");
        assert_eq!(
            value["runs"][0]["results"][0]["locations"][0]["physicalLocation"]["region"]
                ["startLine"],
            42
        );
    }

    #[test]
    fn severity_maps_to_sarif_level() {
        let d = Diagnostic {
            rule_id: "R".into(),
            severity: "INFO".into(),
            message: "m".into(),
            file_path: "f".into(),
            start_line: 1,
            end_line: 1,
            trace: None,
        };
        let sarif = to_sarif(&[d]).unwrap();
        assert!(sarif.contains("\"level\": \"note\""));
    }
}
