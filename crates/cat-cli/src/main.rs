//! CodeAnalysisTool CLI 入口。
//!
//! 阶段一交付：scan（本地全量符号索引）与 symbols 查询。

mod commands;

use cat_core::{Project, Revision};
use cat_ir::Program;
use cat_java::parse_file;
use cat_source::{LocalSourceResolver, SourceRequest, SourceResolver};
use cat_storage::SqliteRepository;
use clap::Parser;
use commands::{Commands, Cli, QueryCommands};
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
        Commands::Query {
            query: QueryCommands::Symbols {
                project_id,
                revision,
                pattern,
                db,
            },
        } => query_symbols(&project_id, &revision, &pattern, &db).await?,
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

async fn scan(
    project_id: &str,
    source_dir: &str,
    revision: &str,
    db_path: &str,
) -> anyhow::Result<()> {
    let resolver = LocalSourceResolver::new(source_dir);
    let paths = cat_source::collect_files(Path::new(source_dir), "java").await?;
    println!("discovered {} java files", paths.len());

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
                continue;
            }
        };
        if let Err(e) = parse_file(&mut program, path, &file.content) {
            eprintln!("warn: parse {}: {e}", path);
        }
    }
    println!(
        "parsed: {} types, {} methods, {} symbols",
        program.types.len(),
        program.methods.len(),
        program.symbols.len()
    );

    if let Some(parent) = Path::new(db_path).parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let repo = SqliteRepository::connect_path(db_path).await?;
    repo.upsert_project(project_id, project_id, "java").await?;
    let version_id = format!("v-{}", uuid_like(revision));
    repo.create_version(&version_id, project_id, revision, None)
        .await?;
    repo.save_program(&version_id, &program).await?;

    let result = serde_json::json!({
        "projectId": project_id,
        "revision": revision,
        "versionId": version_id,
        "status": "COMPLETED",
        "statistics": {
            "files": paths.len(),
            "types": program.types.len(),
            "methods": program.methods.len(),
            "symbols": program.symbols.len(),
        }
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
        let symbol_type = cat_storage::row_string(&row, "symbol_type");
        let qualified_name = cat_storage::row_string(&row, "qualified_name");
        let file_path = cat_storage::row_string(&row, "file_path");
        let start_line = cat_storage::row_i64(&row, "start_line");
        println!("{symbol_type}\t{qualified_name}\t{file_path}:{start_line}");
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
