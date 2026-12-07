//! 存储层集成测试：版本管理、符号持久化、文件哈希与增量失效。

use cat_core::Revision;
use cat_ir::Program;
use cat_storage::SqliteRepository;

/// 每个测试独立的临时数据库，避免共享内存库的版本 id 冲突。
async fn connect_unique(name: &str) -> (SqliteRepository, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("cat-tests-storage-{name}"));
    let _ = std::fs::remove_file(&dir);
    let repo = SqliteRepository::connect_path(dir.to_str().unwrap())
        .await
        .unwrap();
    (repo, dir)
}

fn sample_program(project_id: &str, revision: &str) -> Program {
    let mut program = Program::new(project_id.into(), Revision::new(revision));
    cat_java::parse_file(
        &mut program,
        "src/main/java/com/demo/sample/Sample.java",
        r#"
            package com.demo.sample;
            class Sample {
                private String name;
                public String getName() { return name; }
            }
        "#,
    )
    .unwrap();
    program
}

#[tokio::test]
async fn version_lifecycle_and_symbol_visibility() {
    let (repo, _dir) = connect_unique("lifecycle").await;
    repo.upsert_project("p1", "p1", "java").await.unwrap();
    repo.create_version("v1", "p1", "rev1", None).await.unwrap();

    let program = sample_program("p1", "rev1");
    repo.save_program("v1", &program, "READY").await.unwrap();

    // READY 版本可查询
    let rows = repo.find_symbols("p1", "v1", "Sample").await.unwrap();
    assert!(!rows.is_empty());

    // BUILDING 版本对查询不可见
    repo.create_version("v2", "p1", "rev1", None).await.unwrap();
    repo.save_program("v2", &program, "BUILDING").await.unwrap();
    let rows = repo.find_symbols("p1", "v2", "Sample").await.unwrap();
    assert!(rows.is_empty(), "BUILDING 版本的符号不应可查询");
}

#[tokio::test]
async fn duplicate_scan_is_idempotent() {
    let (repo, _dir) = connect_unique("idempotent").await;
    repo.upsert_project("p1", "p1", "java").await.unwrap();
    repo.create_version("v1", "p1", "rev1", None).await.unwrap();

    let program = sample_program("p1", "rev1");
    repo.save_program("v1", &program, "READY").await.unwrap();
    // 同版本重复写入（幂等）
    repo.save_program("v1", &program, "READY").await.unwrap();

    let rows = repo.find_symbols("p1", "v1", "getName").await.unwrap();
    assert_eq!(rows.len(), 1, "重复扫描不应产生重复符号");
}

#[tokio::test]
async fn file_hashes_roundtrip_and_incremental_copy() {
    let (repo, _dir) = connect_unique("incremental").await;
    repo.upsert_project("p1", "p1", "java").await.unwrap();
    repo.create_version("vbase", "p1", "r1", None)
        .await
        .unwrap();

    let program = sample_program("p1", "r1");
    repo.save_program("vbase", &program, "READY").await.unwrap();
    repo.save_file_hashes(
        "p1",
        "vbase",
        &[
            ("a.java".into(), "hash-a".into()),
            ("b.java".into(), "hash-b".into()),
        ],
    )
    .await
    .unwrap();

    // 增量版本：复制基线符号与哈希
    repo.create_version("vnew", "p1", "r2", Some("r1"))
        .await
        .unwrap();
    repo.copy_symbols("p1", "vbase", "vnew").await.unwrap();
    repo.copy_graph_edges("p1", "vbase", "vnew").await.unwrap();
    repo.save_file_hashes("p1", "vnew", &[("a.java".into(), "hash-a-new".into())])
        .await
        .unwrap();

    let base_hashes = repo.get_file_hashes("p1", "vbase").await.unwrap();
    assert_eq!(base_hashes.len(), 2);

    let new_hashes = repo.get_file_hashes("p1", "vnew").await.unwrap();
    assert_eq!(new_hashes.len(), 1, "新版本只保留当前扫描的文件哈希");

    // 变更文件失效后符号被删除
    repo.delete_symbols_for_files("p1", "vnew", &["a.java".into()])
        .await
        .unwrap();
    let rows = repo.find_symbols("p1", "vnew", "Sample").await.unwrap();
    assert!(rows.is_empty(), "失效文件的符号应被删除");
}
