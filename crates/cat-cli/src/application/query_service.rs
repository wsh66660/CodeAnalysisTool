//! 查询服务：符号、调用图、CFG、DFG、切片与项目管理查询。

use cat_core::Revision;
use cat_ir::Program;
use cat_source::{SourceRequest, SourceResolver};
use cat_storage::DatabaseConfig;
use std::path::Path;

use super::scan_service::{build_source_resolver, uuid_like};

pub async fn query_symbols(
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

pub async fn query_cfg(method: &str, source_dir: &str) -> anyhow::Result<()> {
    let (file, content) = locate_method(source_dir, method).await?;
    let name = method.rsplit('.').next().unwrap_or(method);
    let cfg = cat_cfg::build_cfg(&file, &content, name)?;
    println!("{}", cfg.to_dot());
    Ok(())
}

pub async fn query_dataflow(method: &str, source_dir: &str) -> anyhow::Result<()> {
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

pub async fn query_slice(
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

pub async fn query_callgraph(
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

pub async fn project_list(db_path: &str) -> anyhow::Result<()> {
    let repo = DatabaseConfig::parse(db_path).connect().await?;
    let projects = repo.list_projects().await?;
    println!("{}", serde_json::to_string_pretty(&projects)?);
    Ok(())
}

pub async fn project_status(project_id: &str, db_path: &str) -> anyhow::Result<()> {
    let repo = DatabaseConfig::parse(db_path).connect().await?;
    let status = repo.project_status(project_id).await?;
    println!("{}", serde_json::to_string_pretty(&status)?);
    Ok(())
}
