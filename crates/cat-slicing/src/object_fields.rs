//! 对象字段级 DFG：getter/setter 语义流（优化建议2 第 10 节）。
//!
//! 字段敏感传播的基础实现：基于已解析调用点的方法名前缀识别
//! setter（`x.setFoo(v)` → v 流入 x.foo）与 getter（`v = x.getFoo()`
//! → x.foo 流入 v 的返回值）。集合元素与别名传播属于后续增强。

use cat_core::MethodKey;
use cat_ir::CallSite;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObjectFlowKind {
    /// 实参流入对象字段（setter）。
    ParamToField,
    /// 对象字段流入返回值（getter）。
    FieldToReturn,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectFlow {
    pub kind: ObjectFlowKind,
    /// 接收者（对象）文本，如 `user`。
    pub receiver: String,
    /// 字段名（由 setFoo/getFoo 推导为 foo）。
    pub field: String,
    /// 污点/数据来源节点（setter 实参或 getter 字段）。
    pub from: String,
    /// 数据去向节点（setter 字段或 getter 返回）。
    pub to: String,
}

/// 从方法名推导字段名：setFoo/getFoo → foo。
fn field_of(method_name: &str) -> Option<String> {
    for prefix in ["set", "get"] {
        if let Some(rest) = method_name.strip_prefix(prefix) {
            let first = rest.chars().next()?;
            if first.is_ascii_uppercase() {
                let mut field = rest.to_string();
                field[..1].make_ascii_lowercase();
                return Some(field);
            }
        }
    }
    None
}

/// 从已解析调用点建立对象字段流。
pub fn object_field_flows(call_sites: &[CallSite]) -> Vec<ObjectFlow> {
    let mut flows = Vec::new();
    for site in call_sites {
        let Some(receiver) = &site.receiver else {
            continue;
        };
        let Some(field) = field_of(&site.method_name) else {
            continue;
        };
        let field_node = format!("{}.{}", receiver, field);

        if site.method_name.starts_with("set") {
            for (i, arg) in site.arguments.iter().enumerate() {
                let param_slot = format!("{}:param{}", field_node, i);
                flows.push(ObjectFlow {
                    kind: ObjectFlowKind::ParamToField,
                    receiver: receiver.clone(),
                    field: field.clone(),
                    from: arg.clone(),
                    to: param_slot,
                });
            }
        } else if site.method_name.starts_with("get") {
            flows.push(ObjectFlow {
                kind: ObjectFlowKind::FieldToReturn,
                receiver: receiver.clone(),
                field: field.clone(),
                from: format!("{}.{}", receiver, field),
                to: format!("{}:return", field_node),
            });
        }
    }
    flows
}

/// 判断调用点是否为 getter/setter 语义（供切片/污点引擎复用）。
pub fn is_bean_accessor(site: &CallSite) -> bool {
    field_of(&site.method_name).is_some()
}

/// 由调用点推导字段名的公开入口（供测试与其他引擎使用）。
pub fn bean_field(method_name: &str) -> Option<String> {
    field_of(method_name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cat_core::MethodKey;
    use cat_ir::{CallSite, DispatchType, SourceLocation};

    fn site(method: &str, receiver: &str, args: &[&str]) -> CallSite {
        CallSite {
            caller: MethodKey::new("Caller#m()@h"),
            method_name: method.to_string(),
            receiver: Some(receiver.to_string()),
            arguments: args.iter().map(|s| s.to_string()).collect(),
            location: SourceLocation::new("T.java", 1, 0, 1, 0, 0, 0),
            dispatch_type: DispatchType::Virtual,
            resolved_targets: Vec::new(),
        }
    }

    #[test]
    fn setter_flow_and_getter_flow() {
        let sites = vec![
            site("setName", "user", &["input"]),
            site("getName", "user", &[]),
            site("unrelated", "user", &["x"]),
        ];
        let flows = object_field_flows(&sites);

        let setter = flows
            .iter()
            .find(|f| f.kind == ObjectFlowKind::ParamToField)
            .expect("应存在 setter 字段流");
        assert_eq!(setter.field, "name");
        assert_eq!(setter.from, "input");
        assert!(setter.to.contains("user.name"));

        let getter = flows
            .iter()
            .find(|f| f.kind == ObjectFlowKind::FieldToReturn)
            .expect("应存在 getter 字段流");
        assert_eq!(getter.from, "user.name");

        // 非 getter/setter 的调用不产生字段流
        assert!(flows
            .iter()
            .all(|f| f.field != "unrelated" && f.to.contains("user.name")));
    }

    #[test]
    fn bean_field_helper() {
        assert_eq!(bean_field("setId"), Some("id".into()));
        assert_eq!(bean_field("execute"), None);
    }
}
