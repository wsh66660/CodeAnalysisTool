//! 污点分析服务：解析源码 → CHA 解析调用点 → Worklist 传播 → JSON/SARIF 输出。

use cat_core::Revision;
use cat_ir::Program;
use cat_java::parse_file;
use cat_source::{SourceRequest, SourceResolver};

use super::scan_service::build_source_resolver;

/// 污点分析：解析源码 → CHA 解析调用点 → Worklist 传播 → JSON/SARIF 输出。
pub async fn analyze_taint(
    project_id: &str,
    source_dir: &str,
    source_patterns: &[String],
    sink_patterns: &[String],
    format: &str,
) -> anyhow::Result<()> {
    let resolver = build_source_resolver(source_dir, None);
    let paths = cat_source::collect_files(std::path::Path::new(source_dir), "java").await?;
    let mut program = Program::new(
        project_id.to_string().into(),
        Revision::new(revision_placeholder()),
    );
    let mut file_lines: std::collections::BTreeMap<String, Vec<String>> =
        std::collections::BTreeMap::new();

    let mut missing_files = 0usize;
    let mut failed_files = 0usize;
    let mut limitations: Vec<String> = Vec::new();
    for path in &paths {
        let file = match resolver
            .resolve(SourceRequest {
                project_id: project_id.to_string(),
                revision: "analyze".into(),
                path: path.clone(),
            })
            .await
        {
            Ok(file) => file,
            Err(_) => {
                missing_files += 1;
                limitations.push(format!("{path} could not be retrieved"));
                continue;
            }
        };
        file_lines.insert(
            path.clone(),
            file.content.lines().map(|l| l.to_string()).collect(),
        );
        if parse_file(&mut program, path, &file.content).is_err() {
            failed_files += 1;
            limitations.push(format!("{path} failed to parse"));
        }
    }
    // O51：没有发现污点路径不等于不存在漏洞——分析范围不完整时必须明示
    let analysis_status = if missing_files == 0 && failed_files == 0 {
        "COMPLETE"
    } else {
        "INCOMPLETE"
    };
    let completeness = serde_json::json!({
        "discoveredFiles": paths.len(),
        "parsedFiles": paths.len() - missing_files - failed_files,
        "failedFiles": failed_files,
        "missingFiles": missing_files,
    });

    let resolved = cat_callgraph::resolve(&program).call_sites;

    // 规则 = 内置规则 + CLI 模式（格式 Class.method 或 method）
    let mut rules = cat_taint::builtin_rules();
    for p in source_patterns {
        rules.sources.push(parse_pattern(p));
    }
    for p in sink_patterns {
        rules.sinks.push(parse_pattern(p));
    }

    let mut method_sources = std::collections::BTreeMap::new();
    for m in &program.methods {
        if let Some(lines) = file_lines.get(&m.location.file_path) {
            method_sources.insert(
                m.key.0.clone(),
                cat_taint::MethodSource {
                    key: m.key.0.clone(),
                    file: m.location.file_path.clone(),
                    lines: lines.clone(),
                },
            );
        }
    }

    let (findings, incomplete) = cat_taint::run(
        &program,
        &resolved,
        &method_sources,
        &rules,
        &Default::default(),
    );

    let diagnostics: Vec<cat_export::Diagnostic> = findings
        .iter()
        .map(|f| cat_export::Diagnostic {
            rule_id: f.rule.clone(),
            severity: "ERROR".into(),
            message: format!("taint path: {}", f.path.join(" -> ")),
            file_path: f.file.clone(),
            start_line: f.line,
            end_line: f.line,
            trace: Some(format!("{:?}", f.path)),
        })
        .collect();

    let output = match format {
        "sarif" => cat_export::to_sarif(&diagnostics)?,
        _ => serde_json::json!({
            "projectId": project_id,
            "analysisStatus": analysis_status,
            "completeness": completeness,
            "limitations": limitations,
            "incomplete": incomplete,
            "findings": findings,
        })
        .to_string(),
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::from_str::<serde_json::Value>(&output)?)?
    );
    Ok(())
}

/// 解析 "Class.method" 或 "method" 形式的模式。
fn parse_pattern(p: &str) -> cat_taint::MethodPattern {
    match p.split_once('.') {
        Some((class, method)) => cat_taint::MethodPattern {
            class: class.to_string(),
            method: method.to_string(),
        },
        None => cat_taint::MethodPattern {
            class: String::new(),
            method: p.to_string(),
        },
    }
}

fn revision_placeholder() -> String {
    "analyze".into()
}
