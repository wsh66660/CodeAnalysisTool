//! 符号索引集成测试：类/方法/字段/重载的完整索引。

use cat_ir::Program;

fn parse_fixture(name: &str, rel: &str) -> Program {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let path = root.join("fixtures").join(name).join(rel);
    let content = std::fs::read_to_string(&path).expect("fixture file exists");
    let mut program = Program::new("it".into(), "r".into());
    cat_java::parse_file(&mut program, rel, &content).unwrap();
    program
}

#[test]
fn overload_fixture_indexes_all_signatures() {
    let program = parse_fixture(
        "overload",
        "src/main/java/com/demo/overload/Calculator.java",
    );
    let mut keys: Vec<_> = program
        .methods
        .iter()
        .filter(|m| m.name == "add")
        .map(|m| m.key.0.clone())
        .collect();
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), 3, "三个重载应产生三个不同的 MethodKey");
}

#[test]
fn inheritance_fixture_preserves_hierarchy_kinds() {
    let program = parse_fixture(
        "inheritance",
        "src/main/java/com/demo/inheritance/Greeter.java",
    );
    let interface = program
        .types
        .iter()
        .find(|t| t.symbol.name == "Greeter")
        .expect("接口应被索引");
    assert_eq!(interface.symbol.kind, cat_ir::SymbolKind::Interface);
    assert!(
        program
            .types
            .iter()
            .any(|t| t.symbol.name == "FormalGreeter"),
        "实现类应被索引"
    );
}

#[test]
fn nested_class_fixture_indexes_inner_and_static_nested() {
    let program = parse_fixture("nested-class", "src/main/java/com/demo/nested/Outer.java");
    assert!(program.types.iter().any(|t| t.symbol.name == "Inner"));
    assert!(program
        .types
        .iter()
        .any(|t| t.symbol.name == "StaticNested"));
}
