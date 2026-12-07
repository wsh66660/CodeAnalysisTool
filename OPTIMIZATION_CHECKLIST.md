# OPTIMIZATION_CHECKLIST

从《优化建议.md》提取的全部优化项。已完成项附修改文件与验证方式。

# OPTIMIZATION_CHECKLIST

第一轮清单来自《优化建议.md》（O1–O23，已全部完成）。本轮新增项来自《优化建议2.md》（O24 起）。

## 待完成

（无）

## 已完成

- [x] O24: CI 工程一致性 —— ci.yml（check/test/clippy -D warnings/fmt）+ 清理全部 clippy 告警 | 修改文件: .github/workflows/ci.yml, cat-parser, cat-java, cat-callgraph, cat-cfg, cat-taint, cat-dfg, cat-cli 多处 | 验证方式: `cargo clippy --workspace --all-targets -- -D warnings` 全绿 + `cargo fmt --all -- --check` 无差异 + 37 个测试通过
- [x] O25: 版本 ID 改用 SHA-256（去除 DefaultHasher，使用 revision 的稳定哈希前 16 位） | 修改文件: cat-cli/src/main.rs | 验证方式: 冒烟测试 scan 输出 versionId `v-6ca13d52ca70c883` 且符号查询正常
- [x] O26: Hybrid 错误分类 —— 非 SourceNotFound 的本地硬错误（权限/编码/IO）直接上抛，不静默回退 | 修改文件: cat-source/src/hybrid.rs | 验证方式: 单元测试 hard_local_error_propagates / missing_file_falls_back_and_reports 通过
- [x] O27: Remote API 严格协议 —— deny_unknown_fields + 移除字段 default，缺失字段反序列化即失败 | 修改文件: cat-source/src/remote.rs | 验证方式: `cargo test -p cat-source` 通过
- [x] O28: Points-to Analysis（类型集合传播起步）—— 前端提取 `var = new T(...)` 指向关系，RTA receiver 类型优先使用指向集合 | 修改文件: cat-ir/src/program.rs, cat-java/src/frontend.rs, cat-callgraph/src/rta.rs, cat-ir/src/lib.rs | 验证方式: `cargo test -p cat-callgraph` 2 个测试通过
- [x] O29: 对象字段级 DFG 基础 —— getter/setter 语义流（ParamToField / FieldToReturn） | 修改文件: cat-slicing/src/{lib.rs,object_fields.rs}, cat-slicing/Cargo.toml | 验证方式: `cargo test -p cat-slicing` setter_flow_and_getter_flow 等 4 个测试通过
- [x] O30: TaintConfidence 置信度区分 —— Confirmed/Possible/Unknown；多候选动态分派降为 Possible，预算耗尽降为 Unknown | 修改文件: cat-taint/src/lib.rs | 验证方式: `cargo test -p cat-taint` source_to_sink_via_parameter 通过

- [x] O17: CLI 补全 —— project list/status 命令（analyze taint、slice、query cfg/dataflow/callgraph/symbols 已有） | 修改文件: cat-cli/src/commands.rs, cat-cli/src/main.rs, cat-storage/src/lib.rs | 验证方式: 冒烟测试 project list 输出项目 JSON、project status 输出版本列表 + 63 符号/7 调用边统计
- [x] O18: cat-symbol 独立 crate —— TypeResolver 统一类型层次/字段类型/方法绑定，cat-callgraph CHA/RTA 重构为调用它 | 修改文件: crates/cat-symbol/src/lib.rs, crates/cat-callgraph/src/{lib.rs,rta.rs} | 验证方式: cat-symbol 单元测试通过 + cat-callgraph 2 个测试通过
- [x] O19: 增量分析深化 —— Git Diff 直连（--git-diff 解析 name-status）+ 方法级失效（方法键前缀删除旧调用边） | 修改文件: cat-cli/src/{main.rs,commands.rs}, cat-storage/src/lib.rs | 验证方式: 冒烟测试 git-diff 增量识别 1 changed/11 unchanged、UserDao 符号重解析成功
- [x] O22: 字段读写边（FIELD_READ/FIELD_WRITE）+ 基础 SSA 版本化重命名（cat-dfg::ssa） | 修改文件: cat-ir/src/{program.rs,edge.rs}, cat-java/src/frontend.rs, cat-dfg/src/ssa.rs, cat-cli/src/main.rs | 验证方式: cat-dfg 单元测试 multiple_defs_get_incrementing_versions 通过（a0/a1 版本递增）
- [x] O23: Spring Bean 调用建模（类注解提取 + stereotype 识别 + 构造器注入类型绑定） | 修改文件: cat-ir/src/program.rs, cat-java/src/frontend.rs, crates/cat-symbol/src/lib.rs | 验证方式: cat-symbol 单元测试 spring_bean_annotations_and_injection_binding 通过

## 已完成

- [x] O14: 测试体系扩展 —— generics/multi-module fixtures + 集成测试 crate（parser/symbols/storage/source-resolver 四组 11 个测试） | 修改文件: tests/Cargo.toml, tests/src/lib.rs, tests/tests/parser.rs, tests/tests/symbols.rs, tests/tests/storage.rs, tests/tests/source-resolver.rs, tests/fixtures/generics/*, tests/fixtures/multi-module/*, Cargo.toml | 验证方式: `cargo test -p cat-tests` 全部 11 个测试通过（parser 2、source-resolver 3、storage 3、symbols 3）

- [x] O1: 修复扫描完整性和错误状态（ScanStatistics + PARTIAL/FAILED + stdout/stderr 分离） | 修改文件: cat-core/src/statistics.rs, cat-cli/src/main.rs | 验证方式: 冒烟测试 scan 输出 status/statistics，失败文件计入 failed_files
- [x] O2: 修复 Remote API JSON 协议和 Hash 校验（camelCase + content_hash/size/identity 校验） | 修改文件: cat-source/src/remote.rs | 验证方式: cargo check + 协议字段与设计文档逐条核对
- [x] O3: 实现真正的批量源码获取（POST /files/batch + Hybrid 汇聚缺失文件单次批量请求） | 修改文件: cat-source/src/remote.rs, cat-source/src/hybrid.rs | 验证方式: cargo test 冒烟 + 批量接口回退逻辑审查
- [x] O4: 修复 SymbolKind、方法签名和 ID（保留 interface/enum/record/annotation，标准化签名 + SHA-256 稳定 MethodKey） | 修改文件: cat-java/src/frontend.rs, cat-ir/src/signature.rs | 验证方式: cat-java 单元测试 overloads_have_distinct_keys 通过
- [x] O5: 增加 Import Index 与基础 Type Resolver | 修改文件: cat-java/src/frontend.rs, cat-ir/src/program.rs | 验证方式: cat-java 单元测试 imports_and_call_sites_extracted 通过
- [x] O6: 实现 CallSite 提取（method_invocation + object_creation_expression） | 修改文件: cat-java/src/frontend.rs | 验证方式: cat-taint 单元测试通过（依赖调用点提取）
- [x] O7: 完善 SQLite 幂等写入、事务原子发布与版本状态管理（Upsert + BUILDING/READY 同事务 + 只读 READY） | 修改文件: cat-storage/src/lib.rs | 验证方式: 冒烟测试重复扫描后 query symbols 正常
- [x] O8: 抽象 StorageBackend Repository 接口（SQLite + MySQL 双实现） | 修改文件: cat-storage/src/lib.rs, cat-storage/src/mysql.rs | 验证方式: cargo check -p cat-storage 通过
- [x] O9: 建立统一图结构 cat-graph（邻接索引 + 正/反向遍历） | 修改文件: crates/cat-graph/src/lib.rs | 验证方式: cat-graph 单元测试 forward/backward_reachable 通过
- [x] O10: 实现 CHA/RTA Call Graph（CHA 层次展开 + RTA 实例化类型过滤） | 修改文件: crates/cat-callgraph/src/lib.rs, rta.rs, cha_support.rs | 验证方式: cat-callgraph 2 个单元测试通过（接口→实现解析 + RTA 收窄）
- [x] O11: 实现 CFG（基本块 + if/else/循环/return/throw + try/catch 异常流） | 修改文件: crates/cat-cfg/src/lib.rs | 验证方式: cat-cfg 单元测试 if_else/try_catch 通过
- [x] O12: 实现 DFG（方法内 def-use + 跨方法参数/返回值映射边） | 修改文件: crates/cat-dfg/src/lib.rs, cross_method.rs | 验证方式: cat-dfg 单元测试 simple_def_use_chain / parameter_and_return_edges_built 通过
- [x] O13: 本地源码编码处理（非 UTF-8 报错）与扫描忽略规则（.git/target 等目录 + 符号链接跳过） | 修改文件: cat-source/src/local.rs | 验证方式: cargo check + 冒烟测试扫描正常
- [x] O15: cat-taint 污点分析引擎（Source/Sink/Sanitizer + Worklist 不动点 + 跨方法传播） | 修改文件: crates/cat-taint/src/lib.rs | 验证方式: 单元测试 source_to_sink_via_parameter 通过；CLI 冒烟 3 条 Confirmed 路径
- [x] O16: cat-slicing 程序切片（前向/后向，基于 def-use 依赖图） | 修改文件: crates/cat-slicing/src/lib.rs | 验证方式: 单元测试 backward_slice_excludes_unrelated_vars / forward_slice 通过
- [x] O20: SARIF 2.1.0 输出（cat-export） | 修改文件: crates/cat-export/src/lib.rs | 验证方式: 单元测试 sarif_output_is_valid_structure 通过；CLI --format sarif 冒烟通过
- [x] O21: cat-analysis（AnalysisScope + 预算 + 完整性编排） | 修改文件: crates/cat-analysis/src/lib.rs | 验证方式: 单元测试 scope_includes_callers_and_callees 通过

## 本轮验证记录

- a) 本轮修改文件：O24 —— 新增 `.github/workflows/ci.yml`（check/test/clippy -D warnings/fmt），清理 8 个 crate 的全部 clippy 告警（未使用导入、死代码、冗余绑定）；O25 —— `cat-cli/src/main.rs` uuid_like 改为 SHA-256（删除 DefaultHasher）；O26 —— `cat-source/src/hybrid.rs` 错误分类（非 SourceNotFound 的硬错误直接上抛）；O27 —— `cat-source/src/remote.rs` 严格协议（deny_unknown_fields、移除 default 字段）；O28 —— `cat-ir/src/program.rs`（VarPointsTo）、`cat-java/src/frontend.rs`（var = new 提取）、`cat-callgraph/src/rta.rs`（指向集合优先收窄）；O29 —— 新建 `cat-slicing/src/object_fields.rs`（getter/setter 语义流）；O30 —— `cat-taint/src/lib.rs`（TaintConfidence 三级置信度）。
- b) 验证结果：O24 —— `cargo clippy --workspace --all-targets -- -D warnings` 全绿 + `cargo fmt --all -- --check` 无差异；O25 —— 冒烟 scan 输出 `v-6ca13d52ca70c883` 新格式且符号查询正常；O26 —— cat-source 单元测试 hard_local_error_propagates / missing_file_falls_back_and_reports 通过；O27 —— cat-source 测试通过；O28 —— cat-callgraph 2 个测试通过（含 RTA 收窄场景）；O29 —— cat-slicing setter_flow_and_getter_flow 通过；O30 —— cat-taint source_to_sink_via_parameter 通过；最终 `cargo test --workspace` 全绿（TESTS_EXIT:0）。
- c) 跳过的条目：无。"待完成"条目数量为 0，全部条目已写入"已完成"并附修改文件与验证方式。
- 注：O14 集成测试（11 个测试）与 O17–O23 记录为前几轮交付，本轮已随全量测试回归验证；O19 的 Git Diff 解析针对 `git diff --name-status` 输出文件，仓库内 Git 对象直连留待后续。
