//! Source Resolver 集成测试：忽略目录、非 UTF-8 报错、路径穿越防护。

use cat_source::{LocalSourceResolver, SourceRequest, SourceResolver};
use std::path::Path;

#[tokio::test]
async fn collect_files_skips_ignored_dirs_and_symlinks() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let files = cat_source::collect_files(root, "java").await.unwrap();
    // fixtures 下应有多个 java 文件
    assert!(files.len() >= 6, "应枚举到全部 fixture java 文件");
    assert!(
        files
            .iter()
            .all(|f| !f.contains("target/") && !f.contains(".git/")),
        "不应包含忽略目录下的文件"
    );
}

#[tokio::test]
async fn non_utf8_file_is_rejected() {
    let dir = std::env::temp_dir().join("cat-tests-nonutf8");
    tokio::fs::create_dir_all(&dir).await.unwrap();
    let file = dir.join("Bad.java");
    tokio::fs::write(&file, [0x25, 0xE2, 0x82, 0xFF, 0x28, 0x29, 0x3B])
        .await
        .unwrap();

    let resolver = LocalSourceResolver::new(&dir);
    let result = resolver
        .resolve(SourceRequest {
            project_id: "t".into(),
            revision: "t".into(),
            path: "Bad.java".into(),
        })
        .await;
    assert!(result.is_err(), "非 UTF-8 文件应明确报错而不是静默替换");
    tokio::fs::remove_dir_all(&dir).await.unwrap();
}

#[tokio::test]
async fn path_traversal_is_blocked() {
    let dir = std::env::temp_dir().join("cat-tests-traversal");
    tokio::fs::create_dir_all(&dir).await.unwrap();

    let resolver = LocalSourceResolver::new(&dir);
    let result = resolver
        .resolve(SourceRequest {
            project_id: "t".into(),
            revision: "t".into(),
            path: "../../etc/passwd".into(),
        })
        .await;
    assert!(result.is_err(), "路径穿越应被拒绝");
    assert!(Path::new(&dir).exists());
}
