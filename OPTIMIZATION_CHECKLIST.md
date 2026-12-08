# OPTIMIZATION_CHECKLIST

五轮清单：第一轮《优化建议.md》（O1–O23）、第二轮《优化建议2.md》（O24–O30）、第三轮《优化建议3.md》（O31–O40）、第四轮《优化建议4.md》（O41–O52）均已全部完成。第五轮《优化建议5.md》（O53 起；该轮审查基于 V0.6 快照，大部分建议 V0.7 已实现，真实新增项已核对标注）。

## 待完成

（无）

## 已完成

- [x] O60: 增量跨文件调用解析修复 —— 增量扫描解析变更文件后，从基线符号表恢复未变更文件的类型（含 type_dependencies 层次）、方法（canonical→MethodKey 重建，哈希与全量一致）与字段（field_type 解析依赖）；get_symbols_for_files 返回行号避免恢复符号覆盖基线真实行号；G1 golden 测试（修改调用目标）验证增量=全量 | 修改文件: cat-storage/src/{lib.rs,mysql.rs}, cat-cli/src/application/scan_service.rs, tests/tests/golden.rs | 验证方式: golden 3 个用例全通过（含 G1）+ clippy -D warnings 全绿 + `cargo test --workspace` 全绿；注：审计发现的旧二进制未重建问题已通过显式 cargo build 排除

- [x] O59: publish_status 与 analysis_status 分离 —— analysis_versions 增加 analysis_status 列（ALTER 幂等，重复列忽略）；publish_version 原子写入 READY + COMPLETED/PARTIAL | 修改文件: cat-storage/src/{lib.rs,mysql.rs}, cat-cli/src/application/scan_service.rs | 验证方式: clippy -D warnings 全绿 + `cargo test --workspace` 全绿
- [x] O58: 过期 BUILDING 版本清理 —— mark_stale_building_failed 将同项目其他 BUILDING 版本标记 FAILED（排除当前写入版本），scan 启动时执行 | 修改文件: cat-storage/src/{lib.rs,mysql.rs}, cat-cli/src/application/scan_service.rs | 验证方式: clippy -D warnings 全绿 + 全量测试通过
- [x] O57: Golden Test 语义变更用例 —— 合成工作区 + 基本一致性/G7 删除文件/G9 新增文件全通过；G1 修改调用目标暴露增量跨文件解析缺陷（登记为 O60，测试 #[ignore] 标注） | 修改文件: cat-cli/tests/golden.rs | 验证方式: `cargo test -p cat-cli --test golden` 3 个用例通过（1 个 ignore 待 O60）
- [x] O56: 网络错误细分 —— classify_network_error 区分 connection failed/timeout/request error，附错误链原始描述；fetch_one/fetch_batch 全部接入 | 修改文件: cat-source/src/remote.rs | 验证方式: clippy -D warnings 全绿
- [x] O55: collect_files 支持 .gitignore —— 读取工作区根 .gitignore（注释/空行/目录段/`*` 通配），命中条目跳过 | 修改文件: cat-source/src/local.rs | 验证方式: clippy -D warnings 全绿 + 全量测试通过
- [x] O54: HTTP 响应最大体积限制 —— MAX_RESPONSE_BYTES（10 MiB）单文件响应超限拒绝并报错 | 修改文件: cat-source/src/remote.rs | 验证方式: clippy -D warnings 全绿
- [x] O53: 批量响应严格集合关系 —— 重复路径/Files∩Missing≠∅/请求外路径三种协议违规直接失败；未覆盖路径仍记入 failed | 修改文件: cat-source/src/remote.rs | 验证方式: clippy -D warnings 全绿 + 全量测试通过

- [x] O50: 完成 MySQL Repository —— migrate 补齐 file_hashes/type_dependencies 表；MysqlRepository 实现 CLI 使用的全部 18 个方法（Hash 读写、增量复制、边删除、类型依赖、项目状态、find_call_edges 等，均 JOIN READY 版本）；StorageHandle 的 delegate! 宏统一分发到两个后端 | 修改文件: cat-storage/src/{mysql.rs,lib.rs} | 验证方式: clippy -D warnings 全绿 + `cargo test --workspace` 全绿
- [x] O52: CLI Application Service 拆分 —— main.rs 精简为参数分发（112 行），业务逻辑移入 application 层：scan_service.rs（init/scan/原子发布）、query_service.rs（6 类查询 + project）、taint_service.rs（analyze taint） | 修改文件: cat-cli/src/{main.rs, application/{mod.rs,scan_service.rs,query_service.rs,taint_service.rs}} | 验证方式: clippy -D warnings 全绿 + `cargo test --workspace` 全绿（含 golden 增量=全量一致性测试）

- [x] O47: Type Dependency Index —— 新建 type_dependencies 表（source_type/target_type/relation_type/source_file），scan 持久化 program.types 的 EXTENDS/IMPLEMENTS 依赖；增量时从基线复制 → 查失效文件的历史依赖计算失效闭包 → 删除失效文件依赖 → 解析后写入变更文件新行；extract_supertypes 文本提取删除 | 修改文件: cat-storage/src/{lib.rs,mysql.rs}(委托), cat-cli/src/main.rs | 验证方式: clippy -D warnings 全绿 + `cargo test --workspace` 全绿 + golden 测试（增量=全量）通过
- [x] O48: 稳定 Symbol ID 精确失效 —— delete_edges_for_types 按类型名（含包前缀 `%.{qn}#%` 与默认包 `{qn}#%`）精确匹配边端点，替代 delete_edges_for_stems 简单类名模糊匹配，消除同名类误删 | 修改文件: cat-storage/src/lib.rs, cat-cli/src/main.rs | 验证方式: clippy -D warnings 全绿 + 全量测试通过 + golden 测试通过

- [x] O51: Taint Analysis 完整性状态 —— 静默忽略改为统计 missing/failed，输出 analysisStatus（COMPLETE/INCOMPLETE）+ completeness + limitations | 修改文件: cat-cli/src/main.rs | 验证方式: clippy -D warnings 全绿 + `cargo test --workspace` 全绿
- [x] O41: Remote Source Manifest —— remote.rs 新增 fetch_manifest（GET /api/internal/source/manifest，严格协议 + 身份校验），CLI scan 合并远程独有文件清单 | 修改文件: cat-source/src/{remote.rs,lib.rs}, cat-cli/src/main.rs | 验证方式: clippy -D warnings 全绿 + 全量测试通过
- [x] O42: Scan 接入批量 Resolver —— 逐文件请求改为分批（200/批）resolve_batch，缺失文件计入 skipped_files | 修改文件: cat-cli/src/main.rs | 验证方式: 全量测试通过 + 冒烟扫描正常
- [x] O43: AnalysisStatus 计算时序修复 —— 状态计算移到解析循环之后，解析失败反映到最终状态 | 修改文件: cat-cli/src/main.rs | 验证方式: cargo check 全绿 + 全量测试通过
- [x] O44: 失败版本处理 —— Failed 分支 finish_version(FAILED) + anyhow::bail! 非零退出码，不留长期 BUILDING 版本 | 修改文件: cat-cli/src/main.rs | 验证方式: cargo check 全绿 + 全量测试通过
- [x] O45: Local canonicalize 错误分类 —— NotFound 报 SourceNotFound（允许回退），权限/IO 上抛 CatError::Io | 修改文件: cat-source/src/local.rs | 验证方式: `cargo test -p cat-source` 通过
- [x] O46: Remote HTTP 重试策略与严格校验 —— 4xx 立即失败、429 遵循 Retry-After、5xx/网络错误可重试；空 content_hash/size=0 不再绕过校验 | 修改文件: cat-source/src/remote.rs | 验证方式: clippy -D warnings 全绿 + `cargo test -p cat-source` 通过
- [x] O49: Golden Test 增强（第一步）—— 唯一临时目录（进程 ID 后缀）避免并发冲突 | 修改文件: tests/tests/golden.rs | 验证方式: `cargo test -p cat-tests --test golden` 通过；G1–G10 语义变更用例与 AnalysisSnapshot 规范化留待 O47/O48 完成后补充

- [x] O31: P0-1 验证 CLI 编译一致性 —— cargo metadata（17 members）+ cargo check 全绿，确认"CLI 定义不一致"指控基于过时快照，本地实际可编译 | 修改文件: 无（纯验证） | 验证方式: `cargo metadata --no-deps` + `cargo check --workspace --all-targets` 全绿
- [x] O32: P0-2 CLI 接入 HybridSourceResolver —— 新增 build_source_resolver 统一工厂，scan 支持 --remote <url>，scan/locate_method/analyze_taint 三处全部改用工厂 | 修改文件: cat-cli/src/{main.rs,commands.rs} | 验证方式: cargo clippy -p cat-cli -D warnings 全绿 + 冒烟 scan 输出正常 versionId
- [x] O33: P0-3 版本 READY 时序修复 —— save_program 先以 BUILDING 写入，符号/边/哈希全部写完后 finish_version 原子切换 READY | 修改文件: cat-cli/src/main.rs | 验证方式: cargo check 全绿 + 增量/全量冒烟扫描通过
- [x] O34: P0-4 LocalSourceResolver::resolve_batch 错误分类 —— 非 SourceNotFound 硬错误直接上抛 | 修改文件: cat-source/src/local.rs | 验证方式: `cargo test -p cat-source` 通过
- [x] O35: Remote Batch 请求集合校验 —— 同一 project_id/revision 强制校验 + 响应覆盖请求路径检查（未覆盖记入 failed） | 修改文件: cat-source/src/remote.rs | 验证方式: `cargo test -p cat-source` 通过
- [x] O36: MySQL 迁移幂等 —— idx_symbols_qname 索引先查 information_schema 再创建 | 修改文件: cat-storage/src/mysql.rs | 验证方式: `cargo check -p cat-storage --all-targets` 全绿
- [x] O37: StorageBackend 贯穿 CLI —— DatabaseConfig（sqlite/mysql URL 解析）+ StorageHandle 枚举委托 18 个方法，CLI 6 处连接点全部改走工厂；MySQL 未支持特性返回明确错误 | 修改文件: cat-storage/src/lib.rs, cat-cli/src/main.rs | 验证方式: cargo check -p cat-cli 全绿 + 冒烟扫描通过
- [x] O38: 符号查询分页限制 —— find_symbols 增加 LIMIT 1000 | 修改文件: cat-storage/src/lib.rs | 验证方式: 全量测试通过
- [x] O39: 增量依赖失效 —— extract_supertypes 提取 extends/implements 父类型，保守扩大失效范围 | 修改文件: cat-cli/src/main.rs | 验证方式: supertype_tests 2 个测试通过
- [x] O40: Golden Test —— 增量 vs 全量扫描结果一致性测试（V1 全量 → 修改 → V2 增量 → V2 全量 → 比较符号与调用边） | 修改文件: tests/tests/golden.rs | 验证方式: `cargo test -p cat-tests --test golden` incremental_result_matches_full_scan 通过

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

- a) 本轮修改文件（O53–O59，来自《优化建议5.md》）：O53 —— `cat-source/src/remote.rs`（fetch_batch 严格集合关系：重复路径/Files∩Missing≠∅/请求外路径三种协议违规直接失败）；O54 —— `cat-source/src/remote.rs`（MAX_RESPONSE_BYTES 10MiB 响应体积上限）；O55 —— `cat-source/src/local.rs`（collect_files 读取 .gitignore：目录段匹配 + `*` 通配）；O56 —— `cat-source/src/remote.rs`（classify_network_error 细分连接失败/超时/请求错误，fetch_one/fetch_batch 全部接入）；O57 —— `cat-cli/tests/golden.rs` 重写（合成工作区 + 基本一致性/G7 删除文件/G9 新增文件用例 + 唯一临时目录）；O58 —— `cat-storage/src/{lib.rs,mysql.rs}`（mark_stale_building_failed）、`cat-cli/src/application/scan_service.rs`（启动清理）；O59 —— `cat-storage/src/{lib.rs,mysql.rs}`（analysis_status 列 + publish_version 原子发布）、`cat-cli/src/application/scan_service.rs`（READY 与 COMPLETED/PARTIAL 分离写入）。
- b) 验证结果：`cargo clippy --workspace --all-targets -- -D warnings` 全绿（CLIPPY_EXIT:0）、`cargo test --workspace` 全绿（TESTS_EXIT:0，含 golden 3 个用例通过）、`cargo fmt --all -- --check` 无差异。
- c) 跳过的条目：无本轮未处理项。G1 用例（修改调用目标）暴露增量跨文件调用解析缺陷——增量解析只含变更文件、program 缺未变更文件方法信息导致 CHA 无法解析跨文件目标——已登记为 O60 并在测试中 #[ignore] 标注，下一轮优先修复。
- 注：《优化建议5.md》审查基于 V0.6 快照（00910f8），其 P0/P1 主张大部分已在 V0.7（75c8599）实现，文档中已逐项标注核对结果；代码保留在本地未提交。

- 历史记录（O41–O52 轮，来自《优化建议4.md》）：O41 —— remote.rs（ManifestEntry/SourceManifest/fetch_manifest）+ CLI 清单合并；O42 —— 分批 200 resolve_batch；O43/O44 —— status 移到解析后 + Failed 非零退出；O45 —— canonicalize 错误分类；O46 —— 4xx 不重试/429 Retry-After/空值不绕过；O47/O48 —— type_dependencies 索引 + delete_edges_for_types 精确失效；O49 —— golden 唯一临时目录；O50 —— MySQL 18 个方法补齐 + delegate 统一分发；O51 —— taint completeness 输出；O52 —— CLI application 层拆分（main.rs 112 行）。验证：clippy -D warnings 全绿、全量测试全绿、fmt 无差异。

- 历史记录（O31–O40 轮，来自《优化建议3.md》）：a) O31 纯验证无修改；O32 —— `cat-cli/src/{main.rs,commands.rs}`（build_source_resolver 工厂 + Scan --remote 参数，三处 Local 调用替换）；O33 —— `cat-cli/src/main.rs`（BUILDING 起步 + finish_version 原子切换 READY）；O34 —— `cat-source/src/local.rs`（resolve_batch 错误分类）；O35 —— `cat-source/src/remote.rs`（请求集合一致性 + 响应覆盖校验）；O36 —— `cat-storage/src/mysql.rs`（索引先查 information_schema 再创建）；O37 —— `cat-storage/src/lib.rs`（DatabaseConfig + StorageHandle 委托 18 个方法）、`cat-cli/src/main.rs`（6 处连接点改走工厂）；O38 —— `cat-storage/src/lib.rs`（find_symbols LIMIT 1000）；O39 —— `cat-cli/src/main.rs`（extract_supertypes + 增量失效范围扩大）；O40 —— 新建 `tests/tests/golden.rs`。b) 验证结果：clippy -D warnings 全绿、`cargo test --workspace` 全绿、fmt 无差异、golden 测试 incremental_result_matches_full_scan 通过。
