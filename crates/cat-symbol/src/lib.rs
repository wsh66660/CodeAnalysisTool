//! Symbol Resolver：类型层次、字段类型与方法绑定（设计文档 4.4 节）。
//!
//! 从 Program 的符号索引构建查询结构，供 Call Graph（CHA/RTA）、
//! 污点分析等引擎使用。语法提取在语言前端（cat-java），
//! 语义解析统一收敛到本 crate。

use cat_core::MethodKey;
use cat_ir::{Program, TypeInfo};
use std::collections::HashMap;

pub struct TypeResolver<'a> {
    /// 简单类型名 -> TypeInfo
    types_by_name: HashMap<&'a str, &'a TypeInfo>,
    /// 简单类型名 -> 方法列表
    methods_of_type: HashMap<&'a str, Vec<&'a cat_ir::MethodInfo>>,
    /// 简单类型名 -> (字段名 -> 字段类型)
    fields_of_type: HashMap<String, HashMap<String, String>>,
}

impl<'a> TypeResolver<'a> {
    pub fn build(program: &'a Program) -> Self {
        let types_by_name: HashMap<&'a str, &'a TypeInfo> = program
            .types
            .iter()
            .map(|t| (t.symbol.name.as_str(), t))
            .collect();

        let methods_of_type: HashMap<&'a str, Vec<&'a cat_ir::MethodInfo>> = program
            .methods
            .iter()
            .filter_map(|m| m.owner_type.as_deref().map(|o| (o, m)))
            .fold(HashMap::new(), |mut acc, (owner, m)| {
                acc.entry(owner).or_insert_with(Vec::new).push(m);
                acc
            });

        let mut fields_of_type: HashMap<String, HashMap<String, String>> = HashMap::new();
        for sym in &program.symbols {
            if let cat_ir::SymbolKind::Field = sym.kind {
                if let (Some(owner), Some(sig)) = (sym.owner.as_ref(), sym.signature.as_deref()) {
                    let owner_name = simple_name(&owner.0).to_string();
                    fields_of_type
                        .entry(owner_name)
                        .or_default()
                        .insert(sym.name.clone(), sig.to_string());
                }
            }
        }

        Self {
            types_by_name,
            methods_of_type,
            fields_of_type,
        }
    }

    /// 字段所属类型：owner 简单类名 + 字段名 → 声明类型。
    pub fn field_type(&self, owner_simple: &str, field: &str) -> Option<String> {
        self.fields_of_type
            .get(owner_simple)
            .and_then(|f| f.get(field).cloned())
    }

    /// Spring 构造器注入绑定：字段无声明类型时，回退到构造器中
    /// 同名参数的类型（Spring 按名称匹配注入的场景）。
    pub fn field_type_or_injection(&self, owner_simple: &str, field: &str) -> Option<String> {
        self.field_type(owner_simple, field).or_else(|| {
            self.methods_of_type
                .get(owner_simple)?
                .iter()
                .filter(|m| m.name == owner_simple)
                .flat_map(|c| c.parameters.iter())
                .find(|p| p.name == field)
                .and_then(|p| p.type_name.clone())
        })
    }

    /// 是否为 Spring Bean（类注解含 Spring stereotype）。
    pub fn is_spring_bean(&self, type_simple: &str) -> bool {
        const STEREOTYPES: &[&str] = &[
            "Component", "Service", "Repository", "Controller",
            "RestController", "Configuration",
        ];
        self.types_by_name
            .get(type_simple)
            .map(|info| {
                info.annotations
                    .iter()
                    .any(|a| STEREOTYPES.contains(&a.as_str()))
            })
            .unwrap_or(false)
    }

    /// 某类型中的全部方法（按简单类名查找）。
    pub fn methods_of(&self, type_simple: &str) -> Vec<MethodKey> {
        self.methods_of_type
            .get(type_simple)
            .map(|ms| ms.iter().map(|m| m.key.clone()).collect())
            .unwrap_or_default()
    }

    /// 某类型中与 `name` 同名的方法（CHA 的 None-receiver 分支）。
    pub fn methods_named(&self, type_simple: &str, name: &str) -> Vec<MethodKey> {
        self.methods_of_type
            .get(type_simple)
            .map(|ms| {
                ms.iter()
                    .filter(|m| m.name == name)
                    .map(|m| m.key.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// CHA：类型及其全部子类型中与 `name` 同名的方法键。
    pub fn candidates_in_hierarchy(
        &self,
        base_type: &str,
        name: &str,
    ) -> Vec<MethodKey> {
        let base = strip_generics(base_type);
        let base_simple = simple_name(&base).to_string();
        let mut targets = Vec::new();
        for (type_name, ms) in &self.methods_of_type {
            let in_hierarchy = simple_name(type_name) == base_simple
                || self.is_subtype(type_name, &base);
            if !in_hierarchy {
                continue;
            }
            for m in ms {
                if m.name == name {
                    targets.push(m.key.clone());
                }
            }
        }
        targets
    }

    /// 判断 child 是否为 ancestor 的子类型（沿 superclass/interfaces 链向上）。
    pub fn is_subtype(&self, child: &str, ancestor: &str) -> bool {
        let child_simple = simple_name(child);
        let ancestor_simple = simple_name(ancestor);
        if child_simple == ancestor_simple {
            return true;
        }
        if let Some(info) = self.types_by_name.get(child_simple) {
            for p in parent_names(info) {
                if simple_name(&p) == ancestor_simple || self.is_subtype(&p, ancestor) {
                    return true;
                }
            }
        }
        false
    }
}

/// TypeInfo 的父类型名称列表（superclass + interfaces，去除泛型实参）。
fn parent_names(info: &TypeInfo) -> Vec<String> {
    info.interfaces
        .iter()
        .chain(info.super_class.iter())
        .map(|p| {
            p.split('<')
                .next()
                .unwrap_or(p)
                .trim()
                .trim_start_matches("extends ")
                .trim_start_matches("implements ")
                .trim()
                .to_string()
        })
        .collect()
}

/// 去掉包名，保留简单类型名。
pub fn simple_name(ty: &str) -> &str {
    ty.rsplit('.').next().unwrap_or(ty)
}

/// 去掉泛型实参。
pub fn strip_generics(ty: &str) -> String {
    ty.trim()
        .split('<')
        .next()
        .unwrap_or(ty)
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cat_ir::Program;

    #[test]
    fn hierarchy_and_field_types_resolved() {
        let mut program = Program::new("p".into(), "r".into());
        cat_java::parse_file(
            &mut program,
            "T.java",
            r#"
            interface Greeter { String greet(String n); }
            class FormalGreeter implements Greeter {
                public String greet(String n) { return n; }
            }
            class Client {
                private final Greeter greeter;
                String hello(String n) { return greeter.greet(n); }
            }
        "#,
        )
        .unwrap();

        let resolver = TypeResolver::build(&program);
        let field_type = resolver.field_type("Client", "greeter");
        assert_eq!(field_type.as_deref(), Some("Greeter"));

        let targets = resolver.candidates_in_hierarchy("Greeter", "greet");
        assert_eq!(targets.len(), 2, "接口声明 + 实现类各一个候选");
        assert!(resolver.is_subtype("FormalGreeter", "Greeter"));
    }

    #[test]
    fn spring_bean_annotations_and_injection_binding() {
        let mut program = Program::new("p".into(), "r".into());
        cat_java::parse_file(
            &mut program,
            "T.java",
            r#"
            @Service
            class UserService {
                public String find(Long id) { return ""; }
            }
            @RestController
            class UserController {
                private UserService userService;
                public String get(Long id) { return userService.find(id); }
            }
        "#,
        )
        .unwrap();

        let resolver = TypeResolver::build(&program);
        assert!(resolver.is_spring_bean("UserService"));
        assert!(resolver.is_spring_bean("UserController"));
        assert!(!resolver.is_spring_bean("Greeter"));

        // 构造器注入绑定：字段 userService 的类型来自声明（UserService）
        let field_type = resolver.field_type("UserController", "userService");
        assert_eq!(field_type.as_deref(), Some("UserService"));
    }
}
