//! Golden Test：同一项目全量扫描与增量扫描的分析结果必须一致。
//!
//! 流程：全量扫描 V1 → 修改一个方法得到 V2 → V2 增量扫描 → V2 全量扫描
//! → 比较 Symbols 与 Call Graph Edges 完全一致。

use std::path::Path;
use std::process::Command;

/// workspace 共享的 target 目录下的 CLI 二进制。
fn cli_bin() -> &'static str {
    if cfg!(windows) {
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../target/debug/code-analysis-tool.exe"
        )
    } else {
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../target/debug/code-analysis-tool"
        )
    }
}

/// 运行 CLI 扫描命令。
fn scan(project_id: &str, source: &str, revision: &str, db: &str, extra: &[&str]) {
    let status = Command::new(cli_bin())
        .args([
            "scan",
            "--project-id",
            project_id,
            "--source",
            source,
            "--revision",
            revision,
            "--db",
            db,
        ])
        .args(extra)
        .status()
        .expect("failed to run scan");
    assert!(status.success(), "scan command failed: {status}");
}

/// 查询符号（机器可读输出），返回文本。
fn query_symbols(project_id: &str, revision: &str, db: &str) -> String {
    let out = Command::new(cli_bin())
        .args([
            "query",
            "symbols",
            "--project-id",
            project_id,
            "--revision",
            revision,
            "--pattern",
            "",
            "--db",
            db,
        ])
        .output()
        .expect("failed to run query symbols");
    String::from_utf8(out.stdout).expect("non-utf8 output")
}

/// 查询调用图（机器可读输出），返回文本。
fn query_call_graph(project_id: &str, revision: &str, db: &str) -> String {
    let out = Command::new(cli_bin())
        .args([
            "query",
            "call-graph",
            "--project-id",
            project_id,
            "--revision",
            revision,
            "--function",
            "",
            "--db",
            db,
        ])
        .output()
        .expect("failed to run query call-graph");
    String::from_utf8(out.stdout).expect("non-utf8 output")
}

/// 复制目录（fixtures 只读，测试需要修改副本）。
fn copy_dir(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for entry in walkdir(src) {
        let rel = entry.strip_prefix(src).unwrap();
        let target = dst.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&target).unwrap();
        } else {
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::copy(&entry, &target).unwrap();
        }
    }
}

fn walkdir(root: &Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path.clone());
            }
            out.push(path);
        }
    }
    out
}

#[test]
fn incremental_result_matches_full_scan() {
    // 唯一临时目录：避免并发测试进程互相删除/覆盖数据
    let tmp = std::env::temp_dir().join(format!("cat-golden-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let workspace = tmp.join("ws");
    copy_dir(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/basic")
            .as_path(),
        &workspace,
    );
    let db = tmp.join("golden.db");
    let db = db.to_str().unwrap();

    // 1. 全量扫描 V1
    scan("golden", workspace.to_str().unwrap(), "v1", db, &[]);

    // 2. 修改一个文件（内容变化触发文件级失效与重解析）
    let java_file = {
        let mut found = None;
        for entry in walkdir(&workspace) {
            if entry.file_name().and_then(|s| s.to_str()) == Some("Point.java") {
                found = Some(entry);
            }
        }
        found.expect("Point.java not found in fixture")
    };
    let original = std::fs::read_to_string(&java_file).unwrap();
    let modified = original.replace("record Point", "record Point /* modified */");
    std::fs::write(&java_file, modified).unwrap();

    // 3. V2 增量扫描（基于 v1 基线）
    scan(
        "golden",
        workspace.to_str().unwrap(),
        "v2-inc",
        db,
        &["--mode", "incremental", "--base-revision", "v1"],
    );

    // 4. V2 全量扫描
    scan("golden", workspace.to_str().unwrap(), "v2-full", db, &[]);

    // 5. 比较：增量与全量的符号、调用图必须一致
    let symbols_inc = query_symbols("golden", "v2-inc", db);
    let symbols_full = query_symbols("golden", "v2-full", db);
    assert_eq!(
        symbols_inc, symbols_full,
        "增量扫描与全量扫描的符号结果不一致"
    );

    let edges_inc = query_call_graph("golden", "v2-inc", db);
    let edges_full = query_call_graph("golden", "v2-full", db);
    assert_eq!(
        edges_inc, edges_full,
        "增量扫描与全量扫描的调用图结果不一致"
    );

    std::fs::remove_dir_all(&tmp).ok();
}
