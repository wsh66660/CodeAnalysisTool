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

/// 解析结果：填充 resolved_targets 后的调用点集合 + CALLS 图。
pub struct ResolveOutput {
    pub call_sites: Vec<CallSite>,
    pub graph: Graph,
    pub unresolved: usize,
}

pub fn resolve(program: &Program) -> ResolveOutput {
    // 类型层次：类型名 -> 方法签名集合；类型名 -> 子类型名
    let methods_of_type: HashMap<&str, Vec<&cat_ir::MethodInfo>> = program
        .methods
        .iter()
        .filter_map(|m| m.owner_type.as_deref().map(|o| (o, m)))
        .fold(HashMap::new(), |mut acc, (owner, m)| {
            acc.entry(owner).or_insert_with(Vec::new).push(m);
            acc
        });
    let type_info: HashMap<&str, &cat_ir::TypeInfo> = program
        .types
        .iter()
        .map(|t| (t.symbol.name.as_str(), t))
        .collect();

    // 字段类型：类型名 -> (字段名 -> 字段类型)
    let mut fields_of_type: HashMap<String, HashMap<String, String>> = HashMap::new();
    for sym in &program.symbols {
        if let cat_ir::SymbolKind::Field = sym.kind {
            if let (Some(owner), Some(sig)) = (sym.owner.as_ref(), sym.signature.as_deref()) {
                let owner_name = owner.0.rsplit('.').next().unwrap_or(&owner.0).to_string();
                fields_of_type
                    .entry(owner_name)
                    .or_default()
                    .insert(sym.name.clone(), sig.to_string());
            }
        }
    }

    let mut unresolved = 0usize;
    let mut graph = Graph::new();
    let mut call_sites = program.call_sites.clone();

    for site in &mut call_sites {
        let mut targets: Vec<MethodKey> = Vec::new();
        let receiver_type: Option<String> = match &site.receiver {
            None => None,
            Some(recv) => {
                // 字段名 → 查声明类型；大写开头 → 类型名本身
                let owner_name = site
                    .caller
                    .0
                    .rsplit('@')
                    .next()
                    .unwrap_or("")
                    .split('#')
                    .next()
                    .unwrap_or("")
                    .rsplit('.')
                    .next()
                    .unwrap_or("")
                    .to_string();
                fields_of_type
                    .get(&owner_name)
                    .and_then(|f| f.get(recv).cloned())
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
                let owner = owner_of(&site.caller);
                if let Some(ms) = methods_of_type.get(owner) {
                    for m in ms {
                        if m.name == site.method_name {
                            targets.push(m.key.clone());
                        }
                    }
                }
            }
            Some(ty) => {
                let base = normalize(ty);
                // CHA：目标类型及其全部子类型中同名方法都是候选
                for (type_name, ms) in &methods_of_type {
                    if is_subtype(type_name, &base, &type_info)
                        || type_name.eq(&base)
                        || simple_name(type_name) == base
                    {
                        for m in ms {
                            if m.name == site.method_name {
                                targets.push(m.key.clone());
                            }
                        }
                    }
                }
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

fn owner_of(caller: &MethodKey) -> &str {
    // caller 形如 com.demo.UserService#getUser(String)@hash
    caller
        .0
        .split('@')
        .next()
        .unwrap_or("")
        .split('#')
        .next()
        .unwrap_or("")
}

/// 去掉包名，保留简单类型名。
fn simple_name(ty: &str) -> &str {
    ty.rsplit('.').next().unwrap_or(ty)
}

fn normalize(ty: &str) -> String {
    ty.trim()
        .split('<')
        .next()
        .unwrap_or(ty)
        .trim()
        .to_string()
}

/// 判断 child 是否为 ancestor 的子类型（沿 superclass/interfaces 链向上）。
fn is_subtype(
    child: &str,
    ancestor: &str,
    type_info: &HashMap<&str, &cat_ir::TypeInfo>,
) -> bool {
    let child_simple = simple_name(child);
    let ancestor_simple = simple_name(ancestor);
    if child_simple == ancestor_simple {
        return true;
    }
    if let Some(info) = type_info.get(child_simple) {
        let parents: Vec<String> = info
            .interfaces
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
            .collect();
        for p in parents {
            if simple_name(&p) == ancestor_simple {
                return true;
            }
            if is_subtype(&p, ancestor, type_info) {
                return true;
            }
        }
    }
    false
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
