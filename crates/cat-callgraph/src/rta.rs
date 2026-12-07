//! RTA（Rapid Type Analysis）：基于实例化类型集合过滤调用目标。
//!
//! 与 CHA 的区别：CHA 把声明层次上所有子类型都算作候选，
//! RTA 只保留程序中实际被 `new` 出来的类型（含其子类），
//! 显著缩小动态分派的目标集合。

use cat_core::MethodKey;
use cat_graph::{Edge, Graph};
use cat_ir::{CallSite, DispatchType, Program};
use std::collections::BTreeSet;

use crate::cha_support::{is_subtype, owner_of, simple_name, ResolveOutput};

/// 从构造器调用点收集实例化类型集合（简单类型名）。
pub fn instantiated_types(program: &Program) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    for site in &program.call_sites {
        if site.dispatch_type == DispatchType::Constructor {
            set.insert(simple_name(&site.method_name).to_string());
        }
    }
    set
}

/// RTA 解析：与 CHA 相同的候选展开，但目标类型必须在实例化集合内。
/// 实例化集合为空时退化为 CHA 行为（保守估计）。
pub fn resolve(program: &Program) -> crate::cha_support::ResolveOutput {
    let instantiated = instantiated_types(program);
    let use_rta = !instantiated.is_empty();

    // 类型层次：类型名 -> 方法；类型名 -> 子类型名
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
        // 构造器调用点本身不入 CALLS 图
        if site.dispatch_type == DispatchType::Constructor {
            continue;
        }
        let receiver_type: Option<String> = match &site.receiver {
            None => None,
            Some(recv) => {
                let owner_name = owner_of(&site.caller)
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

        let mut targets: Vec<MethodKey> = Vec::new();
        match receiver_type.as_deref() {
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
                for (type_name, ms) in &methods_of_type {
                    let in_hierarchy = type_name.eq(&base)
                        || simple_name(type_name) == base
                        || is_subtype(type_name, &base, &type_info);
                    if !in_hierarchy {
                        continue;
                    }
                    // RTA 过滤：目标类型必须被实例化（或本身是抽象声明）
                    if use_rta && !instantiated.contains(&simple_name(type_name).to_string()) {
                        continue;
                    }
                    for m in ms {
                        if m.name == site.method_name {
                            targets.push(m.key.clone());
                        }
                    }
                }
            }
        }

        if targets.is_empty() {
            unresolved += 1;
        } else {
            for t in &targets {
                graph.add_edge(Edge::new(site.caller.0.clone(), t.0.clone(), "CALLS"));
            }
        }
        site.resolved_targets = targets;
    }

    crate::cha_support::ResolveOutput {
        call_sites,
        graph,
        unresolved,
    }
}

fn normalize(ty: &str) -> String {
    ty.trim()
        .split('<')
        .next()
        .unwrap_or(ty)
        .trim()
        .to_string()
}

use std::collections::HashMap;

#[cfg(test)]
mod tests {
    use super::*;

    /// 只实例化了一个实现类时，RTA 应把调用目标缩小到该实现。
    #[test]
    fn rta_narrows_to_instantiated_impl() {
        let mut program = Program::new("p".into(), "r".into());
        let src = r#"
            interface Greeter { String greet(String n); }
            class FormalGreeter implements Greeter {
                public String greet(String n) { return "Hello, " + n; }
            }
            class CasualGreeter implements Greeter {
                public String greet(String n) { return "Hi, " + n; }
            }
            class Client {
                private final Greeter greeter;
                String hello(String n) { return greeter.greet(n); }
            }
            class Main {
                void run() {
                    Client c = new Client(new FormalGreeter());
                }
            }
        "#;
        cat_java::parse_file(&mut program, "Test.java", src).unwrap();

        let cha_out = crate::resolve(&program);
        let rta_out = resolve(&program);

        let greet_call = |out: &ResolveOutput| {
            out.call_sites
                .iter()
                .find(|c| c.method_name == "greet" && c.receiver.is_some())
                .map(|c| c.resolved_targets.len())
                .unwrap_or(0)
        };
        assert!(greet_call(&cha_out) >= 2, "CHA 应给出接口和全部实现");
        assert_eq!(
            greet_call(&rta_out),
            1,
            "RTA 只保留被 new 出来的 FormalGreeter"
        );
    }
}
