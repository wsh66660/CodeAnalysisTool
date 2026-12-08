//! Golden Test：同一项目全量扫描与增量扫描的分析结果必须一致。
//!
//! 用例（优化建议5 的 G1/G7/G9 + 基本一致性）：
//! - 基本一致性：修改文件内容（注释）后增量 = 全量；
//! - G1：修改方法体调用目标（Caller 调用 Greeter 改为 OtherGreeter）；
//! - G7：删除 Java 文件（符号、边、Hash 同步删除）；
//! - G9：新增文件（新符号与调用边正确建立）。
//!
//! 每个用例使用进程唯一的临时目录，失败时保留数据用于诊断。

use std::path::{Path, PathBuf};
use std::process::Command;

/// cargo 自动构建并定位的 CLI 二进制（CARGO_BIN_EXE，跨平台可靠）。
fn cli_bin() -> &'static str {
    env!("CARGO_BIN_EXE_code-analysis-tool")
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

fn walkdir(root: &Path) -> Vec<PathBuf> {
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

/// 创建合成工作区：Caller.java 调用 Greeter.greet() 与 OtherGreeter.other()。
fn write_workspace(ws: &Path) {
    let java_dir = ws.join("src/main/java/com/demo");
    std::fs::create_dir_all(&java_dir).unwrap();
    std::fs::write(
        java_dir.join("Greeter.java"),
        "package com.demo;\npublic class Greeter {\n    public String greet() {\n        return \"hi\";\n    }\n}\n",
    )
    .unwrap();
    std::fs::write(
        java_dir.join("OtherGreeter.java"),
        "package com.demo;\npublic class OtherGreeter {\n    public String other() {\n        return \"other\";\n    }\n}\n",
    )
    .unwrap();
    std::fs::write(
        java_dir.join("Caller.java"),
        "package com.demo;\npublic class Caller {\n    private Greeter greeter = new Greeter();\n    private OtherGreeter otherGreeter = new OtherGreeter();\n    public String run() {\n        return greeter.greet() + otherGreeter.other();\n    }\n}\n",
    )
    .unwrap();
}

/// 增量扫描并与全量扫描结果比较（符号 + 调用图）。
fn assert_incremental_equals_full(
    ws: &Path,
    db: &str,
    project: &str,
    rev_inc: &str,
    rev_full: &str,
    base: &str,
) {
    scan(
        project,
        ws.to_str().unwrap(),
        rev_inc,
        db,
        &["--mode", "incremental", "--base-revision", base],
    );
    scan(project, ws.to_str().unwrap(), rev_full, db, &[]);
    let symbols_inc = query_symbols(project, rev_inc, db);
    let symbols_full = query_symbols(project, rev_full, db);
    assert_eq!(
        symbols_inc, symbols_full,
        "增量扫描与全量扫描的符号结果不一致"
    );
    let edges_inc = query_call_graph(project, rev_inc, db);
    let edges_full = query_call_graph(project, rev_full, db);
    assert_eq!(
        edges_inc, edges_full,
        "增量扫描与全量扫描的调用图结果不一致"
    );
}

/// 基本一致性：修改文件内容（注释）后增量 = 全量。
#[test]
fn incremental_result_matches_full_scan() {
    let tmp = std::env::temp_dir().join(format!("cat-golden-basic-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let workspace = tmp.join("ws");
    copy_dir(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/basic")
            .as_path(),
        &workspace,
    );
    let db = tmp.join("golden.db");
    let db = db.to_str().unwrap();

    scan("golden", workspace.to_str().unwrap(), "v1", db, &[]);
    let java_file = java_file(&workspace, "Point.java");
    let original = std::fs::read_to_string(&java_file).unwrap();
    std::fs::write(
        &java_file,
        original.replace("record Point", "record Point /* modified */"),
    )
    .unwrap();

    assert_incremental_equals_full(&workspace, db, "golden", "v2-inc", "v2-full", "v1");
    std::fs::remove_dir_all(&tmp).ok();
}

/// 在工作区中查找指定文件名。
fn java_file(ws: &Path, name: &str) -> PathBuf {
    walkdir(ws)
        .into_iter()
        .find(|p| p.file_name().and_then(|s| s.to_str()) == Some(name))
        .unwrap_or_else(|| panic!("{name} not found in {}", ws.display()))
}

/// G1：修改方法体调用目标（Caller.run 只调用 OtherGreeter.other）。
/// O60 修复后：增量解析时从基线符号表恢复未变更文件的类型与方法，
/// CHA 可正确解析跨文件调用目标。
#[test]
fn g1_modified_call_target_matches_full_scan() {
    let tmp = std::env::temp_dir().join(format!("cat-golden-g1-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let ws = tmp.join("ws");
    write_workspace(&ws);
    let db = tmp.join("golden.db");
    let db = db.to_str().unwrap();

    scan("golden-g1", ws.to_str().unwrap(), "v1", db, &[]);
    std::fs::write(
        java_file(&ws, "Caller.java"),
        "package com.demo;\npublic class Caller {\n    private OtherGreeter otherGreeter = new OtherGreeter();\n    public String run() {\n        return otherGreeter.other();\n    }\n}\n",
    )
    .unwrap();

    assert_incremental_equals_full(&ws, db, "golden-g1", "v2-inc", "v2-full", "v1");
    std::fs::remove_dir_all(&tmp).ok();
}

/// G7 + G9：删除与新增文件后增量 = 全量。
#[test]
fn g7_delete_and_g9_add_file_match_full_scan() {
    let tmp = std::env::temp_dir().join(format!("cat-golden-g7g9-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let ws = tmp.join("ws");
    write_workspace(&ws);
    let db = tmp.join("golden.db");
    let db = db.to_str().unwrap();

    scan("golden-g7g9", ws.to_str().unwrap(), "v1", db, &[]);

    // G7：删除 Greeter.java（旧符号、边、Hash 同步清理）
    std::fs::remove_file(java_file(&ws, "Greeter.java")).unwrap();
    assert_incremental_equals_full(&ws, db, "golden-g7g9", "v2-inc", "v2-full", "v1");

    // G9：新增 Logger.java（新符号与调用边正确建立）
    std::fs::write(
        ws.join("src/main/java/com/demo/Logger.java"),
        "package com.demo;\npublic class Logger {\n    public String tag() {\n        return \"logger\";\n    }\n}\n",
    )
    .unwrap();
    assert_incremental_equals_full(&ws, db, "golden-g7g9", "v3-inc", "v3-full", "v2-inc");

    std::fs::remove_dir_all(&tmp).ok();
}
