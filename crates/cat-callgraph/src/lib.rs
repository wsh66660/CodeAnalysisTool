//! CHA（Class Hierarchy Analysis）调用目标解析。
//!
//! 基于项目类型层次解析 CallSite 的候选目标：
//! - 接收者无类型信息（receiver 为 None）→ 同类方法 + 类层次上的重写方法；
//! - 接收者是字段/参数名 → 查声明的类型名，解析该类型及所有子类型的同名方法；
//! - 接收者是大写开头的类型名 → 静态调用，直接匹配该类型；
//! - 无法解析时记录 unresolved，不猜测唯一目标。

use cat_core::MethodKey;
use cat_graph::{Edge, Graph};
use cat_ir::{CallSite, DispatchType, Program};
use std::collections::HashMap;

pub mod cha_support;
pub mod rta;

use cha_support::{is_subtype, owner_of, simple_name};
pub use cha_support::ResolveOutput;

pub fn resolve(program: &Program) -> ResolveOutput {
    // 语义解析统一由 cat-symbol 提供（类型层次、字段类型、方法绑定）
    let resolver = cat_symbol::TypeResolver::build(program);
    let mut unresolved = 0usize;
    let mut graph = Graph::new();
    let mut call_sites = program.call_sites.clone();

    for site in &mut call_sites {
        let mut targets: Vec<MethodKey> = Vec::new();
        let receiver_type: Option<String> = match &site.receiver {
            None => None,
            Some(recv) => {
                // 字段名 → 查声明类型；大写开头 → 类型名本身
                let owner_name = simple_name(owner_of(&site.caller)).to_string();
                resolver
                    .field_type(&owner_name, recv)
                    .or_else(|| {
                        if recv.chars().next().is_some_and(|c| c.is_uppercase()) {
                            Some(recv.clone())
                        } else {
                            None
                        }
                    })
            }
        };

        match receiver_type.as_deref() {
            // receiver 为 None：同类方法（含继承重写由子类型解析覆盖）
            None => {
                let owner = simple_name(owner_of(&site.caller));
                targets = resolver.methods_named(owner, &site.method_name);
            }
            Some(ty) => {
                // CHA：目标类型及其全部子类型中同名方法都是候选
                targets = resolver.candidates_in_hierarchy(ty, &site.method_name);
            }
        }

        if targets.is_empty() {
            unresolved += 1;
        } else {
            for t in &targets {
                graph.add_edge(Edge::new(
                    site.caller.0.clone(),
                    t.0.clone(),
                    "CALLS",
                ));
            }
        }
        site.resolved_targets = targets;
    }

    ResolveOutput {
        call_sites,
        graph,
        unresolved,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 建议文档第六节的关键用例：接口 → 实现 → 调用点。
    #[test]
    fn interface_call_resolves_to_all_impls() {
        let mut program = Program::new("p".into(), "r".into());
        let src = r#"
            interface UserService { User getUser(Long id); }
            class UserServiceImpl implements UserService {
                public User getUser(Long id) { return new User(id); }
            }
            class UserController {
                private final UserService userService;
                public User getUser(Long id) {
                    return userService.getUser(id);
                }
            }
        "#;
        cat_java::parse_file(&mut program, "Test.java", src).unwrap();

        let out = resolve(&program);
        let controller_get_user = out
            .call_sites
            .iter()
            .find(|c| c.method_name == "getUser" && c.receiver.is_some())
            .expect("call site userService.getUser(id) should exist");
        assert!(
            !controller_get_user.resolved_targets.is_empty(),
            "CHA should resolve userService.getUser to at least the interface/impl methods"
        );
        assert!(out.unresolved < out.call_sites.len());
    }
}
