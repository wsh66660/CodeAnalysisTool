//! CHA 与 RTA 共用的类型层次支持代码。

use cat_core::MethodKey;
use cat_ir::{CallSite, Program};
use std::collections::HashMap;
use std::collections::BTreeSet;

/// 解析结果：填充 resolved_targets 后的调用点集合 + CALLS 图。
pub struct ResolveOutput {
    pub call_sites: Vec<CallSite>,
    pub graph: Graph,
    pub unresolved: usize,
}

use cat_graph::Graph;

pub fn owner_of(caller: &MethodKey) -> &str {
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
pub fn simple_name(ty: &str) -> &str {
    ty.rsplit('.').next().unwrap_or(ty)
}

/// 判断 child 是否为 ancestor 的子类型（沿 superclass/interfaces 链向上）。
pub fn is_subtype(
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

/// 空实现占位：保持 use 语句整洁。
pub type TypeInfoMap<'a> = HashMap<&'a str, &'a cat_ir::TypeInfo>;

#[allow(unused)]
pub fn _placeholder(_: BTreeSet<String>) {}
