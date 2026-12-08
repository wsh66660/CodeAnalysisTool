//! CodeAnalysisTool CLI 入口：只负责参数解析与命令分发。
//!
//! 业务逻辑在 `application` 层：
//! - `scan_service`：init / scan（含增量分析与原子发布）
//! - `query_service`：symbols / call-graph / cfg / dataflow / slice / project
//! - `taint_service`：analyze taint

mod application;
mod commands;

use application::{
    query_service::{
        project_list, project_status, query_callgraph, query_cfg, query_dataflow, query_slice,
        query_symbols,
    },
    scan_service::{init, scan},
    taint_service::analyze_taint,
};
use clap::Parser;
use commands::{Cli, Commands, QueryCommands};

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
