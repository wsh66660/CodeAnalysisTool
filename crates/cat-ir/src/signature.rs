//! 方法签名的标准化与稳定 ID（优化建议 4.2 节）。
//!
//! 直接依赖字符串拼接作为唯一标识在泛型、数组、varargs、内部类
//! 等场景下不稳定，因此先归一化类型，再通过 SHA-256 生成稳定 ID。

use cat_core::MethodKey;

/// 归一化单个类型字符串：
/// - 去掉空白；
/// - 去掉泛型实参（`List<String>` → `List`）；
/// - 包装类型映射为对应基本类型（`java.lang.Integer` → `int` 等）；
/// - 保留数组后缀。
pub fn normalize_type(ty: &str) -> String {
    let mut s = ty.trim().to_string();
    // 去掉泛型实参
    if let Some(angle) = s.find('<') {
        s.truncate(angle);
    }
    s = s.trim().to_string();

    // 数组维度
    let dims = s.matches("[]").count();
    let base = s.replace("[]", "").trim().to_string();

    let canonical = match boxed_name(&base) {
        Some(p) => p,
        None => base,
    };
    let mut out = canonical;
    for _ in 0..dims {
        out.push_str("[]");
    }
    out
}

fn boxed_name(base: &str) -> Option<String> {
    let mapped = match base {
        "java.lang.Integer" | "Integer" => "int",
        "java.lang.Long" | "Long" => "long",
        "java.lang.Double" | "Double" => "double",
        "java.lang.Float" | "Float" => "float",
        "java.lang.Boolean" | "Boolean" => "boolean",
        "java.lang.Byte" | "Byte" => "byte",
        "java.lang.Short" | "Short" => "short",
        "java.lang.Character" | "Character" => "char",
        "java.lang.String" => "String",
        _ => return None,
    };
    Some(mapped.to_string())
}

/// 标准化签名字符串：`owner#name(param1,param2)`。
pub fn canonical_signature(owner: &str, name: &str, param_types: &[String]) -> String {
    let params = param_types
        .iter()
        .map(|p| normalize_type(p))
        .collect::<Vec<_>>()
        .join(",");
    format!("{owner}#{name}({params})")
}

/// 由标准化签名生成稳定的 MethodKey：
/// `可读前缀@sha256 前 16 位`，重载之间必然不同，内容不变时 ID 不变。
pub fn method_key(owner: &str, name: &str, param_types: &[String]) -> MethodKey {
    let canonical = canonical_signature(owner, name, param_types);
    let hash = cat_core::content_hash(canonical.as_bytes());
    let readable = canonical.replace(['#', '(', ')', ','], "_");
    MethodKey::new(format!("{readable}@{}", &hash[..16.min(hash.len())]))
}
