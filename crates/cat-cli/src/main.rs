//! CodeAnalysisTool CLI 入口。
//!
//! 阶段一交付：scan（本地全量符号索引）与 symbols 查询。

mod commands;

use cat_core::{AnalysisStatus, Project, Revision, ScanStatistics};
use cat_ir::Program;
use cat_java::parse_file;
use cat_source::{HybridSourceResolver, RemoteSourceResolver, SourceRequest, SourceResolver};

/// 统一 Source Resolver 工厂：提供 `--remote <url>` 时启用 Hybrid 模式
/// （本地优先，缺失时远程获取并写入缓存），否则退回纯本地。
fn build_source_resolver(source_dir: &str, remote_url: Option<&str>) -> HybridSourceResolver {
    let cache_root = std::path::Path::new("./data/source-cache");
    let remote = remote_url.map(|url| {
        let token = std::env::var("CAT_SOURCE_TOKEN").ok();
        RemoteSourceResolver::new(url, token)
    });
    HybridSourceResolver::new(source_dir, cache_root, remote)
}
use cat_storage::DatabaseConfig;
use clap::Parser;
use commands::{Cli, Commands, QueryCommands};
use std::path::Path;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .with_writer(std::io::stderr)
        .init();

    let cli = Cli::parse();
    match cli.command {
        Commands::Version => {
            println!("code-analysis-tool {}", env!("CARGO_PKG_VERSION"));
        }
        Commands::Project { project } => match project {
            commands::ProjectCommands::List { db } => project_list(&db).await?,
            commands::ProjectCommands::Status { project_id, db } => {
                project_status(&project_id, &db).await?
            }
        },
        Commands::Analyze {
            analyze:
                commands::AnalyzeCommands::Taint {
                    project_id,
                    source,
                    source_patterns,
                    sink_patterns,
                    format,
                },
        } => {
            analyze_taint(
                &project_id,
                &source,
                &source_patterns,
                &sink_patterns,
                &format,
            )
            .await?
        }
        Commands::Init {
            project_id,
            name,
            language,
        } => init(&project_id, &name, &language).await?,
        Commands::Scan {
            project_id,
            source,
            revision,
            db,
            mode,
            base_revision,
            git_diff,
            remote,
        } => {
            scan(
                &project_id,
                &source,
                &revision,
                &db,
                &mode,
                base_revision.as_deref(),
                git_diff.as_deref(),
                remote.as_deref(),
            )
            .await?
        }
        Commands::Query { query } => match query {
            QueryCommands::Symbols {
                project_id,
                revision,
                pattern,
                db,
            } => query_symbols(&project_id, &revision, &pattern, &db).await?,
            QueryCommands::CallGraph {
                project_id,
                revision,
                function,
                db,
            } => query_callgraph(&project_id, &revision, &function, &db).await?,
            QueryCommands::Cfg { method, source } => query_cfg(&method, &source).await?,
            QueryCommands::Slice {
                method,
                variable,
                direction,
                source,
            } => query_slice(&method, &variable, &direction, &source).await?,
            QueryCommands::Dataflow { method, source } => query_dataflow(&method, &source).await?,
        },
    }
    Ok(())
}

async fn init(project_id: &str, name: &str, language: &str) -> anyhow::Result<()> {
    let repo = DatabaseConfig::parse("./data/code-analysis.db")
        .connect()
        .await?;
    repo.upsert_project(project_id, name, language).await?;
    let project = Project {
        id: project_id.to_string().into(),
        name: name.to_string(),
        language: language.to_string(),
    };
    println!("{}", serde_json::to_string_pretty(&project)?);
    Ok(())
}

/// 扫描源码目录：机器可读结果只输出到 stdout，进度日志输出到 stderr。
/// mode = "incremental" 时基于基线版本做文件级失效重解析；
/// 提供 git_diff 文件时以 `git diff --name-status` 输出确定变更集。
#[allow(clippy::too_many_arguments)]
async fn scan(
    project_id: &str,
    source_dir: &str,
    revision: &str,
    db_path: &str,
    mode: &str,
    base_revision: Option<&str>,
    git_diff: Option<&str>,
    remote_url: Option<&str>,
) -> anyhow::Result<()> {
    let resolver = build_source_resolver(source_dir, remote_url);
    let paths = cat_source::collect_files(Path::new(source_dir), "java").await?;
    eprintln!("discovered {} java files", paths.len());

    let mut statistics = ScanStatistics {
        discovered_files: paths.len(),
        ..ScanStatistics::default()
    };

    // 读取全部文件内容与哈希（全量与增量都需要）
    let mut contents: Vec<(String, String, String)> = Vec::new(); // (path, content, hash)
    for path in &paths {
        match resolver
            .resolve(SourceRequest {
                project_id: project_id.to_string(),
                revision: revision.to_string(),
                path: path.clone(),
            })
            .await
        {
            Ok(file) => contents.push((
                file.path.clone(),
                file.content.clone(),
                file.content_hash.clone(),
            )),
            Err(e) => {
                eprintln!("warn: skip {}: {e}", path);
                statistics.skipped_files += 1;
            }
        }
    }

    if let Some(parent) = Path::new(db_path).parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let repo = DatabaseConfig::parse(db_path).connect().await?;
    repo.upsert_project(project_id, project_id, "java").await?;

    let version_id = format!("v-{}", uuid_like(revision));
    let base_version_id = base_revision.map(|b| format!("v-{}", uuid_like(b)));
    repo.create_version(&version_id, project_id, revision, base_revision)
        .await?;

    let is_incremental = mode == "incremental";
    let mut changed_paths: Vec<String> = Vec::new();
    let mut removed_paths: Vec<String> = Vec::new();

    if is_incremental {
        let Some(base_vid) = base_version_id.as_deref() else {
            anyhow::bail!("incremental mode requires --base-revision");
        };
        let base_hashes: std::collections::HashMap<String, String> = repo
            .get_file_hashes(project_id, base_vid)
            .await?
            .into_iter()
            .collect();
        let current: std::collections::HashMap<&str, &str> = contents
            .iter()
            .map(|(p, _, h)| (p.as_str(), h.as_str()))
            .collect();

        // 变更/新增：当前存在且哈希不同（或基线缺失）
        for (path, _, hash) in &contents {
            if base_hashes.get(path).map(|h| h.as_str()) != Some(hash.as_str()) {
                changed_paths.push(path.clone());
            }
        }
        // 删除：基线存在但当前不存在
        for path in base_hashes.keys() {
            if !current.contains_key(path.as_str()) {
                removed_paths.push(path.clone());
            }
        }

        // Git Diff 直连：提供 diff 文件时以其中的变更集为准
        if let Some(diff_path) = git_diff {
            let (diff_changed, diff_removed) = parse_name_status_diff(diff_path)?;
            // 与哈希对比结果取并集
            for p in diff_changed {
                if !changed_paths.contains(&p) {
                    changed_paths.push(p);
                }
            }
            for p in diff_removed {
                if !removed_paths.contains(&p) {
                    removed_paths.push(p);
                }
            }
        }

        eprintln!(
            "incremental: {} changed, {} removed, {} unchanged",
            changed_paths.len(),
            removed_paths.len(),
            contents.len() - changed_paths.len()
        );

        // 未变更文件：直接复用基线符号与调用边
        repo.copy_symbols(project_id, base_vid, &version_id).await?;
        repo.copy_graph_edges(project_id, base_vid, &version_id)
            .await?;

        // 变更/删除文件：文件级失效其符号
        let mut invalid = changed_paths.clone();
        invalid.extend(removed_paths.iter().cloned());
        repo.delete_symbols_for_files(project_id, &version_id, &invalid)
            .await?;

        // 方法级失效：删除基线中这些文件的方法键对应的旧调用边
        let method_keys = repo
            .get_method_keys_for_files(project_id, base_vid, &invalid)
            .await?;
        repo.delete_edges_for_method_prefixes(project_id, &version_id, &method_keys)
            .await?;
        // 兜底：按类简单名清理（覆盖键格式变化的情况）
        let stems: Vec<String> = invalid
            .iter()
            .filter_map(|p| {
                Path::new(p)
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
            })
            .collect();
        // 依赖失效扩大：变更文件的 extends/implements 涉及的父类型，
        // 其动态分派目标可能变化，保守起见把这些类型的旧边一并失效
        let supertypes: Vec<String> = contents
            .iter()
            .filter(|(p, _, _)| changed_paths.contains(p))
            .flat_map(|(_, content, _)| extract_supertypes(content))
            .collect();
        eprintln!(
            "incremental: invalidating supertypes {}",
            supertypes.join(", ")
        );
        let mut stems = stems;
        stems.extend(supertypes);
        repo.delete_edges_for_stems(project_id, &version_id, &stems)
            .await?;
    }

    let status = statistics.status();
    if status == AnalysisStatus::Failed {
        // 关键阶段失败，无法形成有效索引，不写入半成品数据。
        let result = serde_json::json!({
            "projectId": project_id,
            "revision": revision,
            "status": status,
            "statistics": statistics,
        });
        println!("{}", serde_json::to_string_pretty(&result)?);
        return Ok(());
    }

    let mut program = Program::new(project_id.to_string().into(), Revision::new(revision));
    if is_incremental {
        for (path, content, _) in &contents {
            if !changed_paths.contains(path) {
                continue;
            }
            match parse_file(&mut program, path, content) {
                Ok(()) => statistics.parsed_files += 1,
                Err(e) => {
                    eprintln!("warn: parse {}: {e}", path);
                    statistics.failed_files += 1;
                }
            }
        }
    } else {
        for (path, content, _) in &contents {
            match parse_file(&mut program, path, content) {
                Ok(()) => statistics.parsed_files += 1,
                Err(e) => {
                    eprintln!("warn: parse {}: {e}", path);
                    statistics.failed_files += 1;
                }
            }
        }
    }
    eprintln!(
        "parsed: {} types, {} methods, {} symbols",
        program.types.len(),
        program.methods.len(),
        program.symbols.len()
    );

    // 版本以 BUILDING 起步：符号、边、哈希全部写完后再原子切换 READY，
    // 避免中途失败导致不完整版本被查询端当作完整结果
    repo.save_program(&version_id, &program, "BUILDING").await?;

    // CHA 解析调用点，CALLS 边持久化到 graph_edges
    let resolved = cat_callgraph::resolve(&program);
    let mut edges: Vec<cat_storage::GraphEdgeRow> = resolved
        .graph
        .edges()
        .iter()
        .map(|e| cat_storage::GraphEdgeRow {
            id: format!(
                "edge-{}",
                uuid_like(&format!("{revision}:{}:{}", e.source.0, e.target.0))
            ),
            source_id: e.source.0.clone(),
            target_id: e.target.0.clone(),
            edge_type: e.edge_type.clone(),
            properties: None,
        })
        .collect();

    // 字段读写边（FIELD_READ / FIELD_WRITE）
    for (i, fa) in program.field_accesses.iter().enumerate() {
        let kind = match fa.kind {
            cat_ir::FieldAccessKind::Read => "FIELD_READ",
            cat_ir::FieldAccessKind::Write => "FIELD_WRITE",
        };
        edges.push(cat_storage::GraphEdgeRow {
            id: format!(
                "fedge-{}",
                uuid_like(&format!("{revision}:{}:{}:{}", fa.caller.0, fa.field, kind))
            ),
            source_id: fa.caller.0.clone(),
            target_id: format!("field:{}", fa.field),
            edge_type: kind.to_string(),
            properties: None,
        });
        let _ = i;
    }
    if is_incremental {
        // 增量：追加变更文件的边（既有边来自基线复制），不清空
        repo.append_graph_edges(project_id, &version_id, &edges)
            .await?;
    } else {
        repo.save_graph_edges(project_id, &version_id, &edges)
            .await?;
    }
    eprintln!(
        "call graph: {} edges, {} unresolved call sites",
        edges.len(),
        resolved.unresolved
    );

    // 记录本版本文件哈希，供下次增量扫描对比
    let hash_pairs: Vec<(String, String)> = contents
        .iter()
        .map(|(p, _, h)| (p.clone(), h.clone()))
        .collect();
    repo.save_file_hashes(project_id, &version_id, &hash_pairs)
        .await?;

    // 符号、边、哈希全部写入成功后，原子切换为 READY，查询端才可见
    repo.finish_version(&version_id, "READY").await?;

    let result = serde_json::json!({
        "projectId": project_id,
        "revision": revision,
        "versionId": version_id,
        "status": status,
        "mode": mode,
        "statistics": statistics,
        "incremental": {
            "changedFiles": changed_paths.len(),
            "removedFiles": removed_paths.len(),
        },
    });
    println!("{}", serde_json::to_string_pretty(&result)?);
    Ok(())
}

async fn query_symbols(
    project_id: &str,
    revision: &str,
    pattern: &str,
    db_path: &str,
) -> anyhow::Result<()> {
    let repo = DatabaseConfig::parse(db_path).connect().await?;
    let version_id = format!("v-{}", uuid_like(revision));
    let rows = repo.find_symbols(project_id, &version_id, pattern).await?;
    for row in rows {
        println!(
            "{}\t{}\t{}:{}",
            row.symbol_type, row.qualified_name, row.file_path, row.start_line
        );
    }
    Ok(())
}

/// 在本地源码目录中定位包含目标方法的文件（按方法名末段匹配）。
async fn locate_method(source_dir: &str, method: &str) -> anyhow::Result<(String, String)> {
    let name = method.rsplit('.').next().unwrap_or(method).to_string();
    let resolver = build_source_resolver(source_dir, None);
    let paths = cat_source::collect_files(Path::new(source_dir), "java").await?;
    for path in &paths {
        let file = resolver
            .resolve(SourceRequest {
                project_id: "query".into(),
                revision: "query".into(),
                path: path.clone(),
            })
            .await?;
        let mut program = Program::new("query".into(), Revision::new("query"));
        if cat_java::parse_file(&mut program, path, &file.content).is_err() {
            continue;
        }
        if program.methods.iter().any(|m| m.name == name) {
            return Ok((path.clone(), file.content));
        }
    }
    anyhow::bail!("method {method} not found under {source_dir}");
}

async fn query_cfg(method: &str, source_dir: &str) -> anyhow::Result<()> {
    let (file, content) = locate_method(source_dir, method).await?;
    let name = method.rsplit('.').next().unwrap_or(method);
    let cfg = cat_cfg::build_cfg(&file, &content, name)?;
    println!("{}", cfg.to_dot());
    Ok(())
}

async fn query_dataflow(method: &str, source_dir: &str) -> anyhow::Result<()> {
    let (file, content) = locate_method(source_dir, method).await?;
    let name = method.rsplit('.').next().unwrap_or(method);
    let cfg = cat_cfg::build_cfg(&file, &content, name)?;
    let def_use = cat_dfg::analyze(&cfg);
    println!("== defs ==");
    for (var, defs) in &def_use.defs {
        println!("{var}: {}", defs.join(", "));
    }
    println!("== uses ==");
    for (var, uses) in &def_use.uses {
        println!("{var}: {}", uses.join(", "));
    }
    println!("== flows_to ==");
    for e in &def_use.flows_to {
        println!("{}: {} -> {}", e.variable, e.def_at, e.use_at);
    }
    Ok(())
}

/// 污点分析：解析源码 → CHA 解析调用点 → Worklist 传播 → JSON/SARIF 输出。
async fn analyze_taint(
    project_id: &str,
    source_dir: &str,
    source_patterns: &[String],
    sink_patterns: &[String],
    format: &str,
) -> anyhow::Result<()> {
    let resolver = build_source_resolver(source_dir, None);
    let paths = cat_source::collect_files(Path::new(source_dir), "java").await?;
    let mut program = Program::new(
        project_id.to_string().into(),
        Revision::new(revision_placeholder()),
    );
    let mut file_lines: std::collections::BTreeMap<String, Vec<String>> =
        std::collections::BTreeMap::new();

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
            Err(_) => continue,
        };
        file_lines.insert(
            path.clone(),
            file.content.lines().map(|l| l.to_string()).collect(),
        );
        let _ = parse_file(&mut program, path, &file.content);
    }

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

async fn query_slice(
    method: &str,
    variable: &str,
    direction: &str,
    source_dir: &str,
) -> anyhow::Result<()> {
    let (file, content) = locate_method(source_dir, method).await?;
    let name = method.rsplit('.').next().unwrap_or(method);
    let cfg = cat_cfg::build_cfg(&file, &content, name)?;
    let def_use = cat_dfg::analyze(&cfg);
    let direction = match direction {
        "forward" => cat_slicing::SliceDirection::Forward,
        _ => cat_slicing::SliceDirection::Backward,
    };
    let slice = cat_slicing::slice(variable, None, direction, &def_use);
    println!(
        "{} slice of {} ({}):",
        match direction {
            cat_slicing::SliceDirection::Forward => "forward",
            _ => "backward",
        },
        slice.variable,
        slice.positions.len()
    );
    for p in &slice.positions {
        println!("{p}");
    }
    Ok(())
}

/// 解析 `git diff --name-status` 输出：返回 (changed, removed)。
/// 行格式：`M<TAB>path`、`A<TAB>path`、`D<TAB>path`（支持 R100 重命名等三字符状态）。
fn parse_name_status_diff(diff_path: &str) -> anyhow::Result<(Vec<String>, Vec<String>)> {
    let content = std::fs::read_to_string(diff_path)?;
    let mut changed = Vec::new();
    let mut removed = Vec::new();
    for line in content.lines() {
        let Some((status, path)) = line.split_once('\t') else {
            continue;
        };
        let path = path.trim().to_string();
        if path.is_empty() {
            continue;
        }
        match status.trim() {
            s if s.starts_with('D') => removed.push(path),
            _ => changed.push(path),
        }
    }
    Ok((changed, removed))
}

async fn project_list(db_path: &str) -> anyhow::Result<()> {
    let repo = DatabaseConfig::parse(db_path).connect().await?;
    let projects = repo.list_projects().await?;
    println!("{}", serde_json::to_string_pretty(&projects)?);
    Ok(())
}

async fn project_status(project_id: &str, db_path: &str) -> anyhow::Result<()> {
    let repo = DatabaseConfig::parse(db_path).connect().await?;
    let status = repo.project_status(project_id).await?;
    println!("{}", serde_json::to_string_pretty(&status)?);
    Ok(())
}

async fn query_callgraph(
    project_id: &str,
    revision: &str,
    function: &str,
    db_path: &str,
) -> anyhow::Result<()> {
    let repo = DatabaseConfig::parse(db_path).connect().await?;
    let version_id = format!("v-{}", uuid_like(revision));
    let rows = repo
        .find_call_edges(project_id, &version_id, function)
        .await?;
    for row in rows {
        println!("{} -> {}", row.source_id, row.target_id);
    }
    Ok(())
}

/// 由 revision 派生一个稳定的版本 ID 片段。
/// 使用 SHA-256（非 DefaultHasher），保证跨版本/跨平台的持久化 ID 稳定性。
fn uuid_like(revision: &str) -> String {
    let hash = cat_core::content_hash(revision.as_bytes());
    hash[..16].to_string()
}

/// 从 Java 源码提取 extends/implements 涉及的父类型简单名。
/// 增量分析用它保守扩大失效范围：父类型的方法边可能因子类变更而变化。
fn extract_supertypes(source: &str) -> Vec<String> {
    let clause_after = |kw: &str| -> Option<String> {
        let pos = source.find(kw)?;
        let rest = &source[pos + kw.len()..];
        // 子句在 implements 或 { 处结束
        let end = rest
            .find("implements")
            .unwrap_or(rest.len())
            .min(rest.find('{').unwrap_or(rest.len()));
        Some(rest[..end].to_string())
    };

    let mut types = Vec::new();
    for keyword in ["extends", "implements"] {
        if let Some(clause) = clause_after(keyword) {
            for ty in clause.split(',') {
                let ty = ty.trim();
                if !ty.is_empty() {
                    types.push(ty.to_string());
                }
            }
        }
    }
    types.sort();
    types.dedup();
    types
}

#[cfg(test)]
mod supertype_tests {
    use super::extract_supertypes;

    #[test]
    fn extracts_extends_and_implements() {
        let src = "public class AliPaymentService extends BasePay implements PaymentService, Loggable {\n}\n";
        let mut types = extract_supertypes(src);
        types.sort();
        assert_eq!(types, vec!["BasePay", "Loggable", "PaymentService"]);
    }

    #[test]
    fn no_supertypes() {
        assert!(extract_supertypes("class Plain {\n}").is_empty());
    }
}
