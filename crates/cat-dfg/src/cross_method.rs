//! 跨方法数据流：参数/返回值映射（设计文档 8.5 节）。
//!
//! 基于已解析的调用点（CallSite.resolved_targets）建立：
//! - PARAMETER_TO_ARGUMENT：调用者实参 → 被调者形参；
//! - RETURN_TO_CALLER：被调者返回值 → 调用点表达式。
//!
//! 对象字段、集合与别名传播属于后续指针分析增强，不在本模块猜测。

use cat_ir::{CallSite, DispatchType, Program};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CrossEdgeKind {
    ParameterToArgument,
    ReturnToCaller,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrossMethodEdge {
    pub kind: CrossEdgeKind,
    /// 例如 `com.demo.A#f(int)@h1:arg0`
    pub from: String,
    /// 例如 `com.demo.B#g(int)@h2:param0`
    pub to: String,
}

/// 节点标签：方法键 + 槽位。
fn slot(method: &str, slot_name: &str) -> String {
    format!("{method}:{slot_name}")
}

/// 遍历实参（跳过隐式 this）。
fn argument_list(site: &CallSite) -> Vec<String> {
    site.arguments
        .iter()
        .filter(|a| a.as_str() != "this")
        .cloned()
        .collect()
}

/// 为每个解析到唯一或多个目标的调用点建立参数/返回值映射边。
pub fn cross_method_edges(program: &Program) -> Vec<CrossMethodEdge> {
    let method_by_key: HashMap<&str, &cat_ir::MethodInfo> = program
        .methods
        .iter()
        .map(|m| (m.key.0.as_str(), m))
        .collect();

    let mut edges = Vec::new();
    for site in &program.call_sites {
        // 构造器调用点只参与实例化集合（RTA），不建立参数映射
        if site.dispatch_type == DispatchType::Constructor {
            continue;
        }
        if site.resolved_targets.is_empty() {
            continue;
        }
        let args = argument_list(site);
        for target in &site.resolved_targets {
            let params = method_by_key
                .get(target.0.as_str())
                .map(|m| {
                    m.parameters
                        .iter()
                        .map(|p| p.name.clone())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();

            // 实参 i → 形参 i（长度取两者较小值，varargs/重载差异如实截断）
            for (i, _arg) in args.iter().enumerate() {
                let Some(param) = params.get(i) else {
                    break;
                };
                edges.push(CrossMethodEdge {
                    kind: CrossEdgeKind::ParameterToArgument,
                    from: slot(site.caller.0.as_str(), &format!("arg{i}")),
                    to: slot(target.0.as_str(), &format!("param:{param}")),
                });
            }

            // 返回值：调用点不是语句构造（dispatch 非构造器）即视为使用返回值
            edges.push(CrossMethodEdge {
                kind: CrossEdgeKind::ReturnToCaller,
                from: slot(target.0.as_str(), "return"),
                to: slot(
                    site.caller.0.as_str(),
                    &format!("callsite:{}", site.method_name),
                ),
            });
        }
    }
    edges
}

#[cfg(test)]
mod tests {
    use super::*;
    use cat_ir::Program;

    #[test]
    fn parameter_and_return_edges_built() {
        let mut program = Program::new("p".into(), "r".into());
        let src = r#"
            class Service {
                User getUser(Long id) { return null; }
            }
            class Caller {
                private final Service service;
                void m() {
                    User u = service.getUser(1L);
                }
            }
        "#;
        cat_java::parse_file(&mut program, "Test.java", src).unwrap();

        // 先做调用目标解析（模拟 CHA 输出），再建跨方法边
        let target = program
            .methods
            .iter()
            .find(|m| m.name == "getUser")
            .map(|m| m.key.clone())
            .expect("getUser method should be indexed");
        for site in &mut program.call_sites {
            if site.method_name == "getUser" {
                site.resolved_targets.push(target.clone());
            }
        }

        let edges = cross_method_edges(&program);
        assert!(
            edges
                .iter()
                .any(|e| e.kind == CrossEdgeKind::ParameterToArgument && e.to.contains("param:id")),
            "实参 1L 应映射到 getUser 的形参 id"
        );
        assert!(
            edges
                .iter()
                .any(|e| e.kind == CrossEdgeKind::ReturnToCaller && e.from.contains("return")),
            "应存在返回值到调用点的映射边"
        );
    }
}
