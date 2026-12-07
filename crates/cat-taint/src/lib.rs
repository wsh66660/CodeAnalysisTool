//! Taint Analysis：污点传播引擎（设计文档第九节）。
//!
//! Worklist + Fixed-point 算法：
//! - Source 调用点污染其返回值所赋给的局部变量；
//! - 污点沿方法内赋值链（行级数据流近似）与跨方法参数映射传播；
//! - Sink 调用点的参数引用污点变量时报告 CONFIRMED；
//! - Sanitizer 调用清空变量的污点状态；
//! - 分析预算（最大传播步数）超限时结果标记 INCOMPLETE，
//!   不能把因预算未覆盖的路径判为不存在。

use cat_ir::{CallSite, DispatchType, Program};
use std::collections::BTreeMap;

/// 方法模式：匹配调用点的方法名（支持通配 *）与可选的类名片段。
#[derive(Debug, Clone, PartialEq)]
pub struct MethodPattern {
    pub class: String,
    pub method: String,
}

impl MethodPattern {
    pub fn new(class: &str, method: &str) -> Self {
        Self {
            class: class.to_string(),
            method: method.to_string(),
        }
    }

    pub fn matches(&self, call: &CallSite) -> bool {
        // v1 按方法名匹配：类型信息不完整时接收者（如 req）无法反推类名
        self.method == "*"
            || call.method_name == self.method
            || call.method_name.ends_with(&self.method)
    }
}

/// Source / Sink / Sanitizer 规则集。
#[derive(Debug, Clone, Default)]
pub struct Rules {
    pub sources: Vec<MethodPattern>,
    pub sinks: Vec<MethodPattern>,
    pub sanitizers: Vec<MethodPattern>,
}

/// 内置的 Java 常见规则（设计文档 9.2 节示例）。
pub fn builtin_rules() -> Rules {
    Rules {
        sources: vec![
            MethodPattern::new("HttpServletRequest", "getParameter"),
            MethodPattern::new("HttpServletRequest", "getHeader"),
            MethodPattern::new("HttpServletRequest", "getAttribute"),
            MethodPattern::new("ServletRequest", "getParameter"),
        ],
        sinks: vec![
            MethodPattern::new("Statement", "execute"),
            MethodPattern::new("Statement", "executeQuery"),
            MethodPattern::new("Statement", "executeUpdate"),
            MethodPattern::new("Runtime", "exec"),
            MethodPattern::new("ProcessBuilder", "start"),
        ],
        sanitizers: vec![
            MethodPattern::new("", "sanitize"),
            MethodPattern::new("", "escape"),
        ],
    }
}

/// 一条污点路径发现。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct TaintFinding {
    pub rule: String,
    pub severity: Severity,
    /// 置信度：Confirmed=明确路径；Possible=传播经过多候选动态分派；
    /// Unknown=预算耗尽或关键依赖缺失（没有发现不等于不存在漏洞）。
    pub confidence: TaintConfidence,
    pub method: String,
    pub file: String,
    pub line: u32,
    /// 从 Source 到 Sink 的传播路径（人类可读）。
    pub path: Vec<String>,
}

/// 分析结果置信度（优化建议2 第 11 节）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum TaintConfidence {
    Confirmed,
    Possible,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum Severity {
    Confirmed,
    Possible,
    Incomplete,
}

/// 分析预算：超过最大传播步数时停止并标记 INCOMPLETE。
#[derive(Debug, Clone, Copy)]
pub struct Budget {
    pub max_steps: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Self { max_steps: 10_000 }
    }
}

/// 方法体行级信息：文件、源码行（1-based）。
pub struct MethodSource {
    pub key: String,
    pub file: String,
    /// 源码行（0-based Vec，行号 = index + 1）。
    pub lines: Vec<String>,
}

/// 跨方法参数来源记录：(调用者方法键, 实参变量, 调用点行号)。
type ParamOrigin = (String, String, u32);

/// 污点传播引擎入口。
///
/// `resolved` 为 CHA 解析后的调用点；`method_sources` 提供各方法的
/// 源码行（供行级数据流近似）。返回按方法去重后的发现列表。
pub fn run(
    program: &Program,
    resolved: &[CallSite],
    method_sources: &BTreeMap<String, MethodSource>,
    rules: &Rules,
    budget: &Budget,
) -> (Vec<TaintFinding>, bool) {
    let mut incomplete = false;
    let mut steps = 0usize;
    let debug = std::env::var("CAT_DEBUG").is_ok();

    // 污点状态：方法键 -> 被污染的变量/参数名集合 -> 传播路径
    let mut tainted: BTreeMap<String, BTreeMap<String, Vec<String>>> = BTreeMap::new();
    // 待处理队列：(方法键, 变量名, 路径)
    let mut queue: Vec<(String, String, Vec<String>)> = Vec::new();
    // 跨方法参数映射：方法键 -> (形参名 -> [(调用者方法键, 实参变量, 调用点)])
    let mut param_sources: BTreeMap<String, BTreeMap<String, Vec<ParamOrigin>>> = BTreeMap::new();

    // 预建跨方法映射：调用者实参 -> 被调者形参
    for site in resolved {
        if site.dispatch_type == DispatchType::Constructor || site.resolved_targets.is_empty() {
            continue;
        }
        let args: Vec<&String> = site
            .arguments
            .iter()
            .filter(|a| a.as_str() != "this")
            .collect();
        for target in &site.resolved_targets {
            if let Some(m) = program.methods.iter().find(|m| m.key == *target) {
                for (i, arg) in args.iter().enumerate() {
                    if let Some(param) = m.parameters.get(i) {
                        param_sources
                            .entry(target.0.clone())
                            .or_default()
                            .entry(param.name.clone())
                            .or_default()
                            .push((
                                site.caller.0.clone(),
                                arg.to_string(),
                                site.location.start_line,
                            ));
                    }
                }
            }
        }
    }

    // 种子：Source 调用点污染其返回值赋给的变量（行级近似：该行 `var = ...`）
    for site in resolved {
        let is_source = rules.sources.iter().any(|p| p.matches(site));
        if debug {
            eprintln!(
                "seed: site={} line={} is_source={is_source}",
                site.method_name, site.location.start_line
            );
        }
        if !is_source {
            continue;
        }
        let caller = site.caller.0.clone();
        let line_text = method_sources
            .get(&caller)
            .and_then(|s| {
                s.lines
                    .get(site.location.start_line.saturating_sub(1) as usize)
            })
            .cloned()
            .unwrap_or_default();
        if debug {
            eprintln!(
                "seed lookup: caller={caller:?} found={} lines_len={}",
                method_sources.contains_key(&caller),
                method_sources
                    .get(&caller)
                    .map(|s| s.lines.len())
                    .unwrap_or(0)
            );
        }
        if let Some(var) = extract_assigned_var(&line_text) {
            if debug {
                eprintln!("seed push: var={var} line_text={line_text:?}");
            }
            let path = vec![format!(
                "{}:{} source {}",
                caller, site.location.start_line, site.method_name
            )];
            queue.push((caller.clone(), var, path));
        } else if debug {
            eprintln!("seed extract failed: line_text={line_text:?}");
        }
    }

    // Worklist 不动点
    let mut findings: Vec<TaintFinding> = Vec::new();
    // 传播经过多候选动态分派时置 true，置信度降为 Possible
    let mut multicast = false;
    while let Some((method, var, path)) = queue.pop() {
        if debug {
            eprintln!("taint process: method={method} var={var}");
        }
        steps += 1;
        if steps > budget.max_steps {
            incomplete = true;
            break;
        }
        // 已在污点集合中则无需重复处理（不动点已达成）
        if tainted
            .entry(method.clone())
            .or_default()
            .insert(var.clone(), path.clone())
            .is_some()
        {
            continue;
        }

        let source = match method_sources.get(&method) {
            Some(s) => s,
            None => continue,
        };

        // 跨方法：该形参的实参来源也要标记污点（反向：污点实参 → 形参已在
        // 种子阶段由调用方压入；此处把形参污点继续向调用点实参传播的场景
        // 通过 param_sources 反查）
        if let Some(sources) = param_sources.get(&method) {
            if let Some(origin_list) = sources.get(&var) {
                for (caller, arg_var, _line) in origin_list {
                    let mut p = path.clone();
                    p.push(format!(
                        "{}: param {} <- {} {}",
                        method, var, caller, arg_var
                    ));
                    queue.push((caller.clone(), arg_var.clone(), p));
                }
            }
        }

        for (i, line) in source.lines.iter().enumerate() {
            let line_no = i as u32 + 1;
            // Sanitizer：清污
            if rules.sanitizers.iter().any(|p| p.matches_call(line)) && line.contains(&var) {
                if let Some(t) = tainted.get_mut(&method) {
                    t.remove(&var);
                }
                continue;
            }
            // Sink：该行调用 sink 且引用了污点变量
            if let Some(sink) = rules.sinks.iter().find(|p| p.matches_call(line)) {
                if line.contains(&var) && is_argument_reference(line, &var) {
                    let mut p = path.clone();
                    p.push(format!("{}:{} sink {}", method, line_no, sink.method));
                    findings.push(TaintFinding {
                        rule: format!("{} -> {}", "Source", sink.method),
                        severity: Severity::Confirmed,
                        confidence: if multicast {
                            TaintConfidence::Possible
                        } else {
                            TaintConfidence::Confirmed
                        },
                        method: method.clone(),
                        file: source.file.clone(),
                        line: line_no,
                        path: p,
                    });
                }
            }
            // 赋值传播：var = <expr 含污点>
            if line.contains(&var) {
                if let Some(assignee) = extract_assigned_var(line) {
                    if assignee != var {
                        let mut p = path.clone();
                        p.push(format!("{}:{} {} = ...{}", method, line_no, assignee, var));
                        queue.push((method.clone(), assignee, p));
                    }
                }
                // 实参传播：该行是已解析调用点且把 var 作为实参传入
                for site in resolved {
                    if site.caller.0 == method
                        && site.location.start_line == line_no
                        && site.arguments.iter().any(|a| a.contains(&var))
                    {
                        // 多候选动态分派会降低路径置信度
                        if site.resolved_targets.len() > 1 {
                            multicast = true;
                        }
                        for target in &site.resolved_targets {
                            if let Some(m) = program.methods.iter().find(|m| m.key == *target) {
                                for (i, param) in m.parameters.iter().enumerate() {
                                    if site
                                        .arguments
                                        .get(i)
                                        .map(|a| a.contains(&var))
                                        .unwrap_or(false)
                                    {
                                        let mut p = path.clone();
                                        p.push(format!(
                                            "{}:{} call {}({}: {})",
                                            method, line_no, m.name, param.name, var
                                        ));
                                        queue.push((target.0.clone(), param.name.clone(), p));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    if incomplete {
        for f in &mut findings {
            f.severity = Severity::Incomplete;
            f.confidence = TaintConfidence::Unknown;
        }
    }
    (findings, incomplete)
}

impl MethodPattern {
    fn matches_call(&self, line: &str) -> bool {
        // v1 按方法名匹配：变量名（stmt）与类名（Statement）在行文本中
        // 通常不一致，类名仅作提示不参与匹配
        self.method == "*"
            || line.contains(&format!("{}(", self.method))
            || line.contains(&format!(".{}(", self.method))
    }
}

/// 提取 `var = ...` 左侧变量名；非赋值语句返回 None。
fn extract_assigned_var(line: &str) -> Option<String> {
    let idx = line.find('=')?;
    let next = line[idx + 1..].chars().next()?;
    if next == '=' || next == '>' {
        return None;
    }
    let lhs = line[..idx].trim();
    let name = lhs
        .split_whitespace()
        .last()
        .unwrap_or("")
        .trim_start_matches("this.")
        .to_string();
    if name
        .chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_')
    {
        Some(name)
    } else {
        None
    }
}

/// 变量是否作为调用实参出现（出现于括号内的调用位置）。
fn is_argument_reference(line: &str, var: &str) -> bool {
    match line.find('(') {
        Some(open) => line[open..].contains(var),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cat_ir::Program;

    /// 建议文档 9.3 节场景：Source → 局部变量 → 跨方法参数 → Sink。
    #[test]
    fn source_to_sink_via_parameter() {
        let mut program = Program::new("p".into(), "r".into());
        let src = r#"
            class Controller {
                void handle(HttpServletRequest req) {
                    String id = req.getParameter("id");
                    service.query(id);
                }
            }
            class Service {
                void query(String id) {
                    stmt.executeUpdate("select * from t where id = " + id);
                }
            }
        "#;
        cat_java::parse_file(&mut program, "T.java", src).unwrap();

        // 模拟 CHA 解析：query 调用点指向 Service.query
        let target = program
            .methods
            .iter()
            .find(|m| m.name == "query")
            .map(|m| m.key.clone())
            .unwrap();
        for site in &mut program.call_sites {
            if site.method_name == "query" {
                site.resolved_targets.push(target.clone());
            }
        }

        let mut sources: BTreeMap<String, MethodSource> = BTreeMap::new();
        for (i, m) in program.methods.iter().enumerate() {
            sources.insert(
                m.key.0.clone(),
                MethodSource {
                    key: m.key.0.clone(),
                    file: "T.java".into(),
                    lines: format_test(src, i),
                },
            );
        }

        let resolved = program.call_sites.clone();
        let (findings, incomplete) = run(
            &program,
            &resolved,
            &sources,
            &builtin_rules(),
            &Budget::default(),
        );
        if std::env::var("CAT_DEBUG").is_ok() {
            eprintln!(
                "call sites: {:?}",
                resolved
                    .iter()
                    .map(|c| (
                        c.method_name.clone(),
                        c.location.start_line,
                        c.arguments.clone(),
                        c.resolved_targets.len()
                    ))
                    .collect::<Vec<_>>()
            );
            eprintln!(
                "methods: {:?}",
                program
                    .methods
                    .iter()
                    .map(|m| m.key.0.clone())
                    .collect::<Vec<_>>()
            );
            eprintln!("findings: {findings:?}");
        }
        assert!(!incomplete);
        assert!(
            findings
                .iter()
                .any(|f| f.method.contains("Service") && f.path.len() >= 2),
            "应存在从 source 经参数传播到 sink 的完整路径"
        );
    }

    fn format_test(src: &str, _i: usize) -> Vec<String> {
        src.lines().map(|l| l.to_string()).collect()
    }
}
