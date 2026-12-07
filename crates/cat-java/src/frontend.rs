//! Java Frontend：把 Java 源码解析成统一 IR 的符号索引。
//!
//! 覆盖设计文档 4.2 节中的结构声明：package、类/接口/枚举、
//! 方法、构造器、字段、参数与调用点。类型绑定和继承解析
//! 在后续 resolver 层进一步完善。

use cat_core::{CatResult, MethodKey};
use cat_ir::{MethodInfo, ParameterInfo, Program, Symbol, SymbolKind, TypeInfo};
use tree_sitter::Node;

use cat_parser::to_location;

/// 解析单个 Java 文件，把提取到的符号写入 program。
pub fn parse_file(program: &mut Program, file_path: &str, source: &str) -> CatResult<()> {
    let tree = cat_parser::parse_java(file_path, source)?;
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
    walk(
        program,
        root,
        full_source,
        file_path,
        &package,
        &mut class_stack,
    )?;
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
        "import_declaration" => {
            let text = node_text(node, source).trim().to_string();
            let is_static = text.contains("import static");
            let is_wildcard = text.contains(".*;");
            let name = text
                .trim_start_matches("import")
                .trim_start_matches("static")
                .trim()
                .trim_end_matches(';')
                .trim()
                .to_string();
            if !name.is_empty() {
                program.imports.push(cat_ir::ImportInfo {
                    name,
                    is_static,
                    is_wildcard,
                    location: to_location(file_path, source.as_bytes(), &node),
                });
            }
            return Ok(());
        }
        "class_declaration"
        | "interface_declaration"
        | "enum_declaration"
        | "annotation_type_declaration"
        | "record_declaration" => {
            let name_node =
                node.child_by_field_name("name")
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
                "record_declaration" => SymbolKind::Record,
                _ => SymbolKind::Annotation,
            };

            // 类上的注解（modifiers 子节点中的 annotation）
            let mut annotations: Vec<String> = Vec::new();
            let mut mod_cursor = node.walk();
            for child in node.children(&mut mod_cursor) {
                if child.kind() == "modifiers" {
                    let mut mc = child.walk();
                    for ann in child.children(&mut mc) {
                        if ann.kind() == "annotation" || ann.kind() == "marker_annotation" {
                            if let Some(name) = ann.child_by_field_name("name") {
                                let text = node_text(name, source).to_string();
                                annotations
                                    .push(text.rsplit('.').next().unwrap_or(&text).to_string());
                            }
                        }
                    }
                }
            }
            let symbol = Symbol {
                id: cat_core::SymbolId::new(fq_name.clone()),
                kind: symbol_kind.clone(),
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
                .map(|n| {
                    node_text(n, source)
                        .split(',')
                        .map(|s| s.trim().to_string())
                        .collect()
                })
                .unwrap_or_default();
            program.types.push(TypeInfo {
                symbol: Symbol {
                    id: cat_core::SymbolId::new(fq_name.clone()),
                    kind: symbol_kind.clone(),
                    qualified_name: fq_name.clone(),
                    name,
                    owner: None,
                    signature: None,
                    location: to_location(file_path, source.as_bytes(), &node),
                },
                annotations,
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
            let name_node =
                node.child_by_field_name("name")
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
                        parameters.push(ParameterInfo {
                            name: param_name,
                            type_name,
                        });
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
            let fq = cat_ir::signature::canonical_signature(
                &owner_name,
                &name,
                &parameters
                    .iter()
                    .map(|p| p.type_name.clone().unwrap_or_default())
                    .collect::<Vec<_>>(),
            );
            let key = cat_ir::signature::method_key(
                &owner_name,
                &name,
                &parameters
                    .iter()
                    .map(|p| p.type_name.clone().unwrap_or_default())
                    .collect::<Vec<_>>(),
            );
            let body = node.child_by_field_name("body");
            let method = MethodInfo {
                key,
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
            let method_key_str = method.key.0.clone();
            if let Some(ti) = program.types.last_mut() {
                ti.methods.push(method.key.clone());
            }
            program.methods.push(method);
            program.symbols.push(symbol);

            // 提取方法体内的调用点，供后续 Call Graph 解析使用
            if let Some(body) = body {
                collect_call_sites(program, body, source, file_path, &method_key_str);
            }
            // 继续遍历方法体（嵌套类型声明等）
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

/// 递归收集方法体中的 method_invocation 调用点。
/// resolved_targets 留空：目标解析由后续 Call Graph（CHA/RTA）完成。
fn collect_call_sites(
    program: &mut Program,
    node: Node<'_>,
    source: &str,
    file_path: &str,
    caller: &str,
) {
    if node.kind() == "method_invocation" {
        let method_name = node
            .child_by_field_name("name")
            .map(|n| node_text(n, source).to_string())
            .unwrap_or_default();
        let receiver = node
            .child_by_field_name("object")
            .map(|n| node_text(n, source).to_string());
        let dispatch_type = if receiver.is_none() {
            cat_ir::DispatchType::Virtual
        } else if receiver
            .as_deref()
            .map(|r| r.chars().next().map(|c| c.is_uppercase()).unwrap_or(false))
            .unwrap_or(false)
        {
            // 大写开头接收者大概率是类名 → 静态调用
            cat_ir::DispatchType::Static
        } else {
            cat_ir::DispatchType::Virtual
        };
        let arguments = node
            .child_by_field_name("arguments")
            .map(|args| {
                let mut ac = args.walk();
                // named_children 排除 "(" ")" 等匿名括号 token
                args.named_children(&mut ac)
                    .map(|c| node_text(c, source).to_string())
                    .collect()
            })
            .unwrap_or_default();
        program.call_sites.push(cat_ir::CallSite {
            caller: MethodKey::new(caller),
            method_name,
            receiver,
            arguments,
            location: to_location(file_path, source.as_bytes(), &node),
            dispatch_type,
            resolved_targets: Vec::new(),
        });
    }
    // 对象创建：构造器调用点，RTA 用它收集实例化类型集合
    if node.kind() == "object_creation_expression" {
        let type_name = node
            .child_by_field_name("type")
            .map(|n| node_text(n, source).to_string())
            .unwrap_or_default();
        if !type_name.is_empty() {
            let arguments = node
                .child_by_field_name("arguments")
                .map(|args| {
                    let mut ac = args.walk();
                    args.named_children(&mut ac)
                        .map(|c| node_text(c, source).to_string())
                        .collect()
                })
                .unwrap_or_default();
            program.call_sites.push(cat_ir::CallSite {
                caller: MethodKey::new(caller),
                method_name: type_name,
                receiver: None,
                arguments,
                location: to_location(file_path, source.as_bytes(), &node),
                dispatch_type: cat_ir::DispatchType::Constructor,
                resolved_targets: Vec::new(),
            });
        }
    }
    // 局部变量指向关系：Foo x = new Foo(...) → (x, Foo)
    if node.kind() == "variable_declarator" {
        if let Some(value) = node.child_by_field_name("value") {
            if value.kind() == "object_creation_expression" {
                if let Some(type_node) = value.child_by_field_name("type") {
                    if let Some(name_node) = node.child_by_field_name("name") {
                        program.var_points_to.push(cat_ir::VarPointsTo {
                            caller: MethodKey::new(caller),
                            var: node_text(name_node, source).to_string(),
                            type_name: node_text(type_node, source).to_string(),
                            location: to_location(file_path, source.as_bytes(), &node),
                        });
                    }
                }
            }
        }
    }

    // 赋值：左值为字段时记录 FIELD_WRITE
    if node.kind() == "assignment_expression" {
        if let Some(left) = node.child_by_field_name("left") {
            if left.kind() == "field_expression" {
                if let Some(field_node) = left.child_by_field_name("field") {
                    program.field_accesses.push(cat_ir::FieldAccess {
                        caller: MethodKey::new(caller),
                        kind: cat_ir::FieldAccessKind::Write,
                        owner: left
                            .child_by_field_name("object")
                            .map(|n| node_text(n, source).to_string()),
                        field: node_text(field_node, source).to_string(),
                        location: to_location(file_path, source.as_bytes(), &left),
                    });
                }
            }
        }
        // 递归处理右侧表达式
        if let Some(right) = node.child_by_field_name("right") {
            collect_call_sites(program, right, source, file_path, caller);
        }
        return;
    }

    // 字段读取：this.name / obj.name 形式的字段访问
    if node.kind() == "field_expression" {
        if let Some(field_node) = node.child_by_field_name("field") {
            program.field_accesses.push(cat_ir::FieldAccess {
                caller: MethodKey::new(caller),
                kind: cat_ir::FieldAccessKind::Read,
                owner: node
                    .child_by_field_name("object")
                    .map(|n| node_text(n, source).to_string()),
                field: node_text(field_node, source).to_string(),
                location: to_location(file_path, source.as_bytes(), &node),
            });
        }
    }

    let mut cursor = node.walk();
    let children: Vec<Node> = node.children(&mut cursor).collect();
    for child in children {
        collect_call_sites(program, child, source, file_path, caller);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_src(src: &str) -> Program {
        let mut program = Program::new("p".into(), "r".into());
        parse_file(&mut program, "Test.java", src).unwrap();
        program
    }

    #[test]
    fn interface_and_class_kinds_preserved() {
        let program =
            parse_src("interface A { void m(); } class B implements A { public void m() {} }");
        let kinds: Vec<(&str, &SymbolKind)> = program
            .types
            .iter()
            .map(|t| (t.symbol.name.as_str(), &t.symbol.kind))
            .collect();
        assert!(kinds.contains(&("A", &SymbolKind::Interface)));
        assert!(kinds.contains(&("B", &SymbolKind::Class)));
    }

    #[test]
    fn overloads_have_distinct_keys() {
        let program =
            parse_src("class C { int f(int a) { return a; } double f(double a) { return a; } }");
        let mut keys: Vec<_> = program.methods.iter().map(|m| m.key.clone()).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), 2, "重载方法必须有不同的 MethodKey");
    }

    #[test]
    fn imports_and_call_sites_extracted() {
        let program =
            parse_src("import java.util.List; class C { void m() { foo(); } void foo() {} }");
        assert_eq!(program.imports.len(), 1);
        assert!(program.imports[0].name.contains("java.util.List"));
        assert!(
            program.call_sites.iter().any(|c| c.method_name == "foo"),
            "方法体内的调用点应被提取"
        );
    }
}
