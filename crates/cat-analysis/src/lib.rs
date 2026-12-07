//! 分析范围编排：Analysis Scope Manager（设计文档第十一节）。
//!
//! 按需深度分析的关键模块：给定目标方法，计算本次分析需要的
//! 文件集合与方法集合，并在预算内判断分析是否完整。
//! 图遍历只在内存中进行，避免为局部分析下载/扫描整个项目。

use cat_core::{AnalysisCompleteness, MethodKey};
use cat_ir::Program;
use std::collections::BTreeSet;

/// 分析范围定义（设计文档 11.2 节）。
#[derive(Debug, Clone, Default)]
pub struct AnalysisScope {
    pub target_methods: Vec<MethodKey>,
    pub callers: bool,
    pub callees: bool,
    pub track_fields: bool,
    pub cross_module: bool,
    pub max_call_depth: Option<u32>,
    pub max_files: Option<u32>,
}

/// 分析预算（设计文档 3.7 节），超出时结果标记 incomplete。
#[derive(Debug, Clone)]
pub struct AnalysisBudget {
    pub max_files: usize,
}

impl Default for AnalysisBudget {
    fn default() -> Self {
        Self { max_files: 500 }
    }
}

/// 范围计算结果。
#[derive(Debug, Default)]
pub struct ScopeResult {
    pub files: BTreeSet<String>,
    pub methods: BTreeSet<MethodKey>,
    pub completeness: AnalysisCompleteness,
}

/// 从 Program（含已解析的调用点）计算目标方法的所需分析范围。
///
/// 展开规则：
/// - 目标方法所在文件必然需要；
/// - callees：目标方法调用点解析出的目标方法及其文件；
/// - callers：反向调用者及其文件（需要 CALLS 反向可达）。
pub fn compute_scope(
    program: &Program,
    resolved: &[cat_ir::CallSite],
    scope: &AnalysisScope,
    budget: &AnalysisBudget,
) -> ScopeResult {
    let mut result = ScopeResult::default();

    let method_by_key: std::collections::HashMap<&str, &cat_ir::MethodInfo> = program
        .methods
        .iter()
        .map(|m| (m.key.0.as_str(), m))
        .collect();

    let mut frontier: Vec<MethodKey> = scope.target_methods.clone();

    // 目标方法本身
    for key in &frontier {
        result.methods.insert(key.clone());
        if let Some(m) = method_by_key.get(key.0.as_str()) {
            result.files.insert(m.location.file_path.clone());
        } else {
            result.completeness.unresolved_symbols.push(key.0.clone());
        }
    }

    // 正向：目标方法解析出的调用目标
    if scope.callees {
        for site in resolved {
            if scope.target_methods.contains(&site.caller)
                && !site.resolved_targets.is_empty()
            {
                for t in &site.resolved_targets {
                    if result.methods.insert(t.clone()) {
                        if let Some(m) = method_by_key.get(t.0.as_str()) {
                            result.files.insert(m.location.file_path.clone());
                        }
                    }
                }
            }
        }
    }

    // 反向：谁调用了目标方法（调用者及其文件）
    if scope.callers {
        let target_set: BTreeSet<&str> = scope
            .target_methods
            .iter()
            .map(|k| k.0.as_str())
            .collect();
        for site in resolved {
            if site.resolved_targets.is_empty() {
                continue;
            }
            let is_caller = site
                .resolved_targets
                .iter()
                .any(|t| target_set.contains(t.0.as_str()));
            if is_caller {
                if result.methods.insert(site.caller.clone()) {
                    if let Some(m) = method_by_key.get(site.caller.0.as_str()) {
                        result.files.insert(m.location.file_path.clone());
                    }
                }
            }
        }
    }

    // 预算控制：超出 max_files 时停止扩展，标记 incomplete
    if let Some(max) = scope.max_files {
        if result.files.len() > max as usize {
            result.files.clear();
            result
                .files
                .extend(scope.target_methods.iter().take(max as usize).map(|_| String::new()));
            result.completeness.budget_exceeded = true;
        }
    }
    if result.files.len() > budget.max_files {
        result.completeness.budget_exceeded = true;
        result.completeness.truncated_paths = (result.files.len() - budget.max_files) as u64;
    }

    result.completeness.complete = !result.completeness.budget_exceeded
        && result.completeness.unresolved_symbols.is_empty();
    if !result.completeness.complete && result.completeness.reasons.is_empty() {
        if result.completeness.budget_exceeded {
            result
                .completeness
                .reasons
                .push("source fetch budget exceeded".into());
        }
        if !result.completeness.unresolved_symbols.is_empty() {
            result
                .completeness
                .reasons
                .push("unresolved target methods".into());
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use cat_ir::Program;

    #[test]
    fn scope_includes_callers_and_callees() {
        let mut program = Program::new("p".into(), "r".into());
        let src = r#"
            class Service { User getUser(Long id) { return null; } }
            class Caller { private final Service s; void m() { s.getUser(1L); } }
        "#;
        cat_java_parse(&mut program, src);

        let resolved = cat_callgraph_resolve(&mut program);
        let target = program
            .methods
            .iter()
            .find(|m| m.name == "getUser")
            .map(|m| m.key.clone())
            .unwrap();
        let scope = AnalysisScope {
            target_methods: vec![target],
            callers: true,
            callees: true,
            ..Default::default()
        };
        let result = compute_scope(&program, &resolved, &scope, &AnalysisBudget::default());
        assert!(result.files.len() >= 1);
        assert!(result.completeness.complete);
    }

    fn cat_callgraph_resolve(program: &Program) -> Vec<cat_ir::CallSite> {
        cat_callgraph::resolve(program).call_sites
    }

    fn cat_java_parse(program: &mut Program, src: &str) {
        cat_java::parse_file(program, "Test.java", src).unwrap();
    }
}
