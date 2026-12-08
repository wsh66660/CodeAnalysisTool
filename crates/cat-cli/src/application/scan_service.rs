//! Scan 应用服务：源码发现（含远程清单合并）、批量获取、全量/增量分析、原子发布。

use cat_core::{content_hash, AnalysisStatus, Project, Revision, ScanStatistics};
use cat_ir::{FieldAccessKind, Program};
use cat_java::parse_file;
use cat_source::{HybridSourceResolver, RemoteSourceResolver, SourceRequest, SourceResolver};
use cat_storage::{DatabaseConfig, GraphEdgeRow, TypeDependencyRow};
use std::path::Path;

/// 统一 Source Resolver 工厂：提供 `--remote <url>` 时启用 Hybrid 模式
/// （本地优先，缺失时远程获取并写入缓存），否则退回纯本地。
pub fn build_source_resolver(source_dir: &str, remote_url: Option<&str>) -> HybridSourceResolver {
    let cache_root = Path::new("./data/source-cache");
    let remote = remote_url.map(|url| {
        let token = std::env::var("CAT_SOURCE_TOKEN").ok();
        RemoteSourceResolver::new(url, token)
    });
    HybridSourceResolver::new(source_dir, cache_root, remote)
}

/// 由 revision 派生一个稳定的版本 ID 片段。
/// 使用 SHA-256（非 DefaultHasher），保证跨版本/跨平台的持久化 ID 稳定性。
pub fn uuid_like(revision: &str) -> String {
    let hash = content_hash(revision.as_bytes());
    hash[..16].to_string()
}

pub async fn init(project_id: &str, name: &str, language: &str) -> anyhow::Result<()> {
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
pub async fn scan(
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
    let mut paths = cat_source::collect_files(Path::new(source_dir), "java").await?;

    // O41：远程清单合并——远程独有但本地不存在的文件也进入分析范围
    if let Some(url) = remote_url {
        let remote = RemoteSourceResolver::new(url, std::env::var("CAT_SOURCE_TOKEN").ok());
        match remote.fetch_manifest(project_id, revision).await {
            Ok(entries) => {
                let mut merged = 0;
                for entry in entries {
                    if !paths.contains(&entry.path) {
                        paths.push(entry.path);
                        merged += 1;
                    }
                }
                eprintln!(
                    "manifest: {} remote-only files merged, {} total",
                    merged,
                    paths.len()
                );
            }
            Err(e) => eprintln!("warn: source manifest unavailable: {e}"),
        }
    }
    eprintln!("discovered {} java files", paths.len());

    let mut statistics = ScanStatistics {
        discovered_files: paths.len(),
        ..ScanStatistics::default()
    };

    // O42：分批批量获取（本地优先，缺失时远程批量），替代逐文件请求
    let mut contents: Vec<(String, String, String)> = Vec::new(); // (path, content, hash)
    for chunk in paths.chunks(200) {
        let requests: Vec<SourceRequest> = chunk
            .iter()
            .map(|path| SourceRequest {
                project_id: project_id.to_string(),
                revision: revision.to_string(),
                path: (*path).clone(),
            })
            .collect();
        let batch = resolver.resolve_batch(requests).await?;
        statistics.skipped_files += chunk.len() - batch.len();
        for file in batch {
            contents.push((
                file.path.clone(),
                file.content.clone(),
                file.content_hash.clone(),
            ));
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

        // 未变更文件：直接复用基线符号、调用边与类型依赖
        repo.copy_symbols(project_id, base_vid, &version_id).await?;
        repo.copy_graph_edges(project_id, base_vid, &version_id)
            .await?;
        repo.copy_type_dependencies(project_id, base_vid, &version_id)
            .await?;

        // 变更/删除文件：文件级失效其符号
        let mut invalid = changed_paths.clone();
        invalid.extend(removed_paths.iter().cloned());

        // O47：失效闭包——从持久化的类型依赖索引查询变更/删除文件的
        // extends/implements 目标类型（文件删除后仍可查其历史依赖），
        // 对这些类型的旧调用边做精确失效
        let deps = repo
            .get_type_dependencies_for_files(project_id, &version_id, &invalid)
            .await?;
        let mut affected_types: Vec<String> = deps.iter().map(|d| d.target_type.clone()).collect();
        affected_types.extend(deps.iter().map(|d| d.source_type.clone()));
        affected_types.sort();
        affected_types.dedup();
        eprintln!(
            "incremental: invalidating dependent types {}",
            affected_types.join(", ")
        );

        repo.delete_symbols_for_files(project_id, &version_id, &invalid)
            .await?;

        // 方法级失效：删除基线中这些文件的方法键对应的旧调用边
        let method_keys = repo
            .get_method_keys_for_files(project_id, base_vid, &invalid)
            .await?;
        repo.delete_edges_for_method_prefixes(project_id, &version_id, &method_keys)
            .await?;

        // O48：基于类型名的精确失效（含包前缀），替代简单类名模糊匹配
        repo.delete_edges_for_types(project_id, &version_id, &affected_types)
            .await?;

        // 删除失效文件的类型依赖记录（变更文件解析后重新写入）
        repo.delete_type_dependencies_for_files(project_id, &version_id, &invalid)
            .await?;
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

    // O43：状态计算必须在全部分析阶段结束之后，解析失败要反映到最终状态
    let status = statistics.status();

    // O47：类型依赖索引持久化。增量模式下 program 只含变更文件的类型，
    // 只写入新行（失效文件的旧行已在上面删除）
    let type_deps: Vec<TypeDependencyRow> = program
        .types
        .iter()
        .flat_map(|t| {
            let source = t.symbol.qualified_name.clone();
            let file = t.symbol.location.file_path.clone();
            let mut rows = Vec::new();
            if let Some(sc) = &t.super_class {
                rows.push(TypeDependencyRow {
                    source_type: source.clone(),
                    target_type: sc.clone(),
                    relation_type: "EXTENDS".into(),
                    source_file: file.clone(),
                });
            }
            for i in &t.interfaces {
                rows.push(TypeDependencyRow {
                    source_type: source.clone(),
                    target_type: i.clone(),
                    relation_type: "IMPLEMENTS".into(),
                    source_file: file.clone(),
                });
            }
            rows
        })
        .collect();
    if !type_deps.is_empty() {
        repo.save_type_dependencies(project_id, &version_id, &type_deps)
            .await?;
    }

    // 版本以 BUILDING 起步：符号、边、哈希全部写完后再原子切换 READY，
    // 避免中途失败导致不完整版本被查询端当作完整结果
    repo.save_program(&version_id, &program, "BUILDING").await?;

    // CHA 解析调用点，CALLS 边持久化到 graph_edges
    let resolved = cat_callgraph::resolve(&program);
    let mut edges: Vec<GraphEdgeRow> = resolved
        .graph
        .edges()
        .iter()
        .map(|e| GraphEdgeRow {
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
    for fa in program.field_accesses.iter() {
        let kind = match fa.kind {
            FieldAccessKind::Read => "FIELD_READ",
            FieldAccessKind::Write => "FIELD_WRITE",
        };
        edges.push(GraphEdgeRow {
            id: format!(
                "fedge-{}",
                uuid_like(&format!("{revision}:{}:{}:{}", fa.caller.0, fa.field, kind))
            ),
            source_id: fa.caller.0.clone(),
            target_id: format!("field:{}", fa.field),
            edge_type: kind.to_string(),
            properties: None,
        });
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

    // O44：Failed 版本标记 FAILED 并以非零退出码结束，不留长期 BUILDING 的版本
    if status == AnalysisStatus::Failed {
        repo.finish_version(&version_id, "FAILED").await?;
        anyhow::bail!(
            "scan failed: {} of {} files failed to parse",
            statistics.failed_files,
            statistics.discovered_files
        );
    }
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
