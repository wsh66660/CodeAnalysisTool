//! Java Frontend：把 Java 源码解析成统一 IR 的符号索引。
//!
//! 覆盖设计文档 4.2 节中的结构声明：package、类/接口/枚举、
//! 方法、构造器、字段、参数与调用点。类型绑定和继承解析
//! 在后续 resolver 层进一步完善。

use cat_core::{CatResult, MethodKey};
use cat_ir::{MethodInfo, ParameterInfo, Program, Symbol, SymbolKind, TypeInfo};
use tree_sitter::Node;

use cat_parser::{field_text, to_location};

/// 解析单个 Java 文件，把提取到的符号写入 program。
pub fn parse_file(program: &mut Program, file_path: &str, source: &str) -> CatResult<()> {
    let mut tree = cat_parser::parse_java(file_path, source)?;
    let root = tree.root_node();

    // package 声明
    let mut package = String::new();
    let mut cursor = root.walk();
    for child in root.children(&mut cursor) {
        if child.kind() == "package_declaration" {
            package = node_text(child, source)
                .trim_start_matches("package")
                .trim_end_matches(';')
                .trim()
                .to_string();
        }
    }

    let full_source = source;
    let mut class_stack: Vec<String> = Vec::new();
    walk(program, root, full_source, file_path, &package, &mut class_stack)?;
    Ok(())
}

fn node_text<'a>(node: Node<'_>, source: &'a str) -> &'a str {
    node.utf8_text(source.as_bytes()).unwrap_or("")
}

fn qualified(package: &str, enclosing: &[String], name: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if !package.is_empty() {
        parts.push(package);
    }
    parts.extend(enclosing.iter().map(|s| s.as_str()));
    parts.push(name);
    parts.join(".")
}

/// 深度优先遍历类型声明，收集类型、方法、字段符号。
fn walk(
    program: &mut Program,
    node: Node<'_>,
    source: &str,
    file_path: &str,
    package: &str,
    class_stack: &mut Vec<String>,
) -> CatResult<()> {
    let kind = node.kind();
    match kind {
        "class_declaration" | "interface_declaration" | "enum_declaration" | "annotation_type_declaration" => {
            let name_node = node
                .child_by_field_name("name")
                .ok_or_else(|| cat_core::CatError::Parse {
                    file: file_path.to_string(),
                    message: "type declaration without name".into(),
                })?;
            let name = node_text(name_node, source).to_string();
            let fq_name = qualified(package, class_stack, &name);

            let symbol_kind = match kind {
                "class_declaration" => SymbolKind::Class,
                "interface_declaration" => SymbolKind::Interface,
                "enum_declaration" => SymbolKind::Enum,
                _ => SymbolKind::Class,
            };
            let symbol = Symbol {
                id: cat_core::SymbolId::new(fq_name.clone()),
                kind: symbol_kind,
                qualified_name: fq_name.clone(),
                name: name.clone(),
                owner: None,
                signature: None,
                location: to_location(file_path, source.as_bytes(), &node),
            };
            program.symbols.push(symbol);

            // super class / interfaces
            let super_class = node
                .child_by_field_name("superclass")
                .map(|n| node_text(n, source).to_string());
            let interfaces: Vec<String> = node
                .child_by_field_name("interfaces")
                .map(|n| node_text(n, source).split(',').map(|s| s.trim().to_string()).collect())
                .unwrap_or_default();
            program.types.push(TypeInfo {
                symbol: Symbol {
                    id: cat_core::SymbolId::new(fq_name.clone()),
                    kind: SymbolKind::Class,
                    qualified_name: fq_name.clone(),
                    name,
                    owner: None,
                    signature: None,
                    location: to_location(file_path, source.as_bytes(), &node),
                },
                super_class,
                interfaces,
                methods: Vec::new(),
                fields: Vec::new(),
            });

            class_stack.push(fq_name);
            walk_children(program, node, source, file_path, package, class_stack)?;
            class_stack.pop();
            return Ok(());
        }
        "method_declaration" | "constructor_declaration" => {
            let owner_name = class_stack.last().cloned().unwrap_or_default();
            let name_node = node
                .child_by_field_name("name")
                .ok_or_else(|| cat_core::CatError::Parse {
                    file: file_path.to_string(),
                    message: "method declaration without name".into(),
                })?;
            let name = node_text(name_node, source).to_string();

            // 参数签名
            let params_node = node.child_by_field_name("parameters");
            let mut parameters = Vec::new();
            if let Some(params) = params_node {
                let mut pc = params.walk();
                for p in params.children(&mut pc) {
                    if p.kind() == "formal_parameter" || p.kind() == "spread_parameter" {
                        let type_name = p
                            .child_by_field_name("type")
                            .map(|t| node_text(t, source).to_string());
                        let param_name = p
                            .child_by_field_name("name")
                            .map(|n| node_text(n, source).to_string())
                            .unwrap_or_default();
                        parameters.push(ParameterInfo { name: param_name, type_name });
                    }
                }
            }
            let return_type = node
                .child_by_field_name("type")
                .map(|t| node_text(t, source).to_string());
            let signature = format!(
                "{}({})",
                name,
                parameters
                    .iter()
                    .map(|p| p.type_name.clone().unwrap_or_default())
                    .collect::<Vec<_>>()
                    .join(",")
            );
            let fq = format!("{}#{}", owner_name, signature);
            let body = node.child_by_field_name("body");
            let method = MethodInfo {
                key: MethodKey::new(fq.clone()),
                owner_type: Some(owner_name.clone()),
                name: name.clone(),
                parameters,
                return_type,
                location: to_location(file_path, source.as_bytes(), &node),
                body_range: body.map(|b| (b.start_byte() as u32, b.end_byte() as u32)),
            };
            let symbol = Symbol {
                id: cat_core::SymbolId::new(fq.clone()),
                kind: if kind == "method_declaration" {
                    SymbolKind::Method
                } else {
                    SymbolKind::Constructor
                },
                qualified_name: fq.clone(),
                name,
                owner: Some(cat_core::SymbolId::new(owner_name)),
                signature: Some(signature),
                location: method.location.clone(),
            };
            if let Some(ti) = program.types.last_mut() {
                ti.methods.push(method.key.clone());
            }
            program.methods.push(method);
            program.symbols.push(symbol);

            // 继续遍历方法体（收集调用点交给后续 Call Graph 阶段）
            walk_children(program, node, source, file_path, package, class_stack)?;
            return Ok(());
        }
        "field_declaration" => {
            let owner_name = class_stack.last().cloned();
            let field_type = node
                .child_by_field_name("type")
                .map(|t| node_text(t, source).to_string());
            let mut pc = node.walk();
            for decl in node.children(&mut pc) {
                if decl.kind() != "variable_declarator" {
                    continue;
                }
                if let Some(name_node) = decl.child_by_field_name("name") {
                    let name = node_text(name_node, source).to_string();
                    let fq = match &owner_name {
                        Some(owner) => format!("{owner}.{}", name),
                        None => name.clone(),
                    };
                    let symbol = Symbol {
                        id: cat_core::SymbolId::new(fq.clone()),
                        kind: SymbolKind::Field,
                        qualified_name: fq,
                        name,
                        owner: owner_name.clone().map(cat_core::SymbolId::new),
                        signature: field_type.clone(),
                        location: to_location(file_path, source.as_bytes(), &name_node),
                    };
                    if let Some(ti) = program.types.last_mut() {
                        ti.fields.push(symbol.id.clone());
                    }
                    program.symbols.push(symbol);
                }
            }
            return Ok(());
        }
        _ => {}
    }
    walk_children(program, node, source, file_path, package, class_stack)
}

fn walk_children(
    program: &mut Program,
    node: Node<'_>,
    source: &str,
    file_path: &str,
    package: &str,
    class_stack: &mut Vec<String>,
) -> CatResult<()> {
    let mut cursor = node.walk();
    let children: Vec<Node> = node.children(&mut cursor).collect();
    for child in children {
        walk(program, child, source, file_path, package, class_stack)?;
    }
    Ok(())
}
