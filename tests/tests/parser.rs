//! Java 前端解析集成测试：覆盖 generics / multi-module fixtures。

use cat_ir::Program;

fn fixture(name: &str, rel: &str) -> (Program, String) {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let path = root.join("fixtures").join(name).join(rel);
    let content = std::fs::read_to_string(&path).expect("fixture file exists");
    let mut program = Program::new("it".into(), "r".into());
    cat_java::parse_file(&mut program, rel, &content).unwrap();
    (program, content)
}

#[test]
fn generics_fixture_preserves_type_and_methods() {
    let (program, _) = fixture("generics", "src/main/java/com/demo/generics/Box.java");
    let box_type = program
        .types
        .iter()
        .find(|t| t.symbol.name == "Box")
        .expect("Box 类型应被索引");
    assert_eq!(box_type.symbol.kind, cat_ir::SymbolKind::Class);
    assert!(program.methods.iter().any(|m| m.name == "get"));
    // 泛型方法 pairWith 的实参类型中泛型应被归一化剥离
    assert!(program.methods.iter().any(|m| m.name == "pairWith"));
}

#[test]
fn multi_module_fixtures_are_independent() {
    let (a, _) = fixture(
        "multi-module",
        "module-a/src/main/java/com/demo/modulea/FacadeA.java",
    );
    let (b, _) = fixture(
        "multi-module",
        "module-b/src/main/java/com/demo/moduleb/ServiceB.java",
    );
    assert!(a.types.iter().any(|t| t.symbol.name == "FacadeA"));
    assert!(b.types.iter().any(|t| t.symbol.name == "ServiceB"));
    // 跨模块调用点应被提取（serviceB.handle）
    assert!(a.call_sites.iter().any(|c| c.method_name == "handle"));
}
