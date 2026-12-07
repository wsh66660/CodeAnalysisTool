//! CodeAnalysisTool CLI 入口。
//!
//! 阶段一交付：scan（本地全量符号索引）与 symbols 查询。

mod commands;

use cat_core::{AnalysisStatus, Project, Revision, ScanStatistics};
use cat_ir::Program;
use cat_java::parse_file;
use cat_source::{LocalSourceResolver, SourceRequest, SourceResolver};
use cat_storage::SqliteRepository;
use clap::Parser;
use commands::{Cli, Commands, QueryCommands};
use std::path::Path;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info".into()),
        )
        .with_writer(std::io::stderr)
        .init();

    let cli = Cli::parse();
    match cli.command {
        Commands::Version => {
            println!("code-analysis-tool {}", env!("CARGO_PKG_VERSION"));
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
        } => scan(&project_id, &source, &revision, &db).await?,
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
        },
    }
    Ok(())
}

async fn init(project_id: &str, name: &str, language: &str) -> anyhow::Result<()> {
    let repo = SqliteRepository::connect_path("./data/code-analysis.db").await?;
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
async fn scan(
    project_id: &str,
    source_dir: &str,
    revision: &str,
    db_path: &str,
) -> anyhow::Result<()> {
    let resolver = LocalSourceResolver::new(source_dir);
    let paths = cat_source::collect_files(Path::new(source_dir), "java").await?;
    eprintln!("discovered {} java files", paths.len());

    let mut statistics = ScanStatistics {
        discovered_files: paths.len(),
        ..ScanStatistics::default()
    };
    let mut program = Program::new(project_id.to_string().into(), Revision::new(revision));
    for path in &paths {
        let file = match resolver
            .resolve(SourceRequest {
                project_id: project_id.to_string(),
                revision: revision.to_string(),
                path: path.clone(),
            })
            .await
        {
            Ok(file) => file,
            Err(e) => {
                eprintln!("warn: skip {}: {e}", path);
                statistics.skipped_files += 1;
                continue;
            }
        };
        match parse_file(&mut program, path, &file.content) {
            Ok(()) => statistics.parsed_files += 1,
            Err(e) => {
                eprintln!("warn: parse {}: {e}", path);
                statistics.failed_files += 1;
            }
        }
    }
    eprintln!(
        "parsed: {} types, {} methods, {} symbols",
        program.types.len(),
        program.methods.len(),
        program.symbols.len()
    );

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

    if let Some(parent) = Path::new(db_path).parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let repo = SqliteRepository::connect_path(db_path).await?;
    repo.upsert_project(project_id, project_id, "java").await?;
    let version_id = format!("v-{}", uuid_like(revision));
    repo.create_version(&version_id, project_id, revision, None)
        .await?;
    repo.save_program(&version_id, &program, "READY").await?;

    // CHA 解析调用点，CALLS 边持久化到 graph_edges
    let resolved = cat_callgraph::resolve(&program);
    let edges: Vec<cat_storage::GraphEdgeRow> = resolved
        .graph
        .edges()
        .iter()
        .enumerate()
        .map(|(i, e)| cat_storage::GraphEdgeRow {
            id: format!("edge-{i}"),
            source_id: e.source.0.clone(),
            target_id: e.target.0.clone(),
            edge_type: e.edge_type.clone(),
            properties: None,
        })
        .collect();
    repo.save_graph_edges(project_id, &version_id, &edges)
        .await?;
    eprintln!(
        "call graph: {} edges, {} unresolved call sites",
        edges.len(),
        resolved.unresolved
    );

    let result = serde_json::json!({
        "projectId": project_id,
        "revision": revision,
        "versionId": version_id,
        "status": status,
        "statistics": statistics,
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
    let repo = SqliteRepository::connect_path(db_path).await?;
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

async fn query_callgraph(
    project_id: &str,
    revision: &str,
    function: &str,
    db_path: &str,
) -> anyhow::Result<()> {
    let repo = SqliteRepository::connect_path(db_path).await?;
    let version_id = format!("v-{}", uuid_like(revision));
    let rows = repo.find_call_edges(project_id, &version_id, function).await?;
    for row in rows {
        println!("{} -> {}", row.source_id, row.target_id);
    }
    Ok(())
}

/// 由 revision 派生一个稳定的版本 ID 片段。
fn uuid_like(revision: &str) -> String {
    format!("{:x}", md5ish(revision.as_bytes()))
}

fn md5ish(bytes: &[u8]) -> u64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}
