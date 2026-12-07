# CodeAnalysisTool

Rust 开发的独立静态代码分析工具，面向 AI 代码诊断的程序结构分析、数据流分析和安全分析引擎。

## 定位

- **独立二进制 CLI**，不依赖 JDK 运行环境。
- 第一阶段支持 **Java**，通过语言前端扩展其他语言。
- **Local First + Remote Fallback**：优先读取本地源码，缺失时向 Spring Boot 服务端按需获取。
- 首次全量建立项目基础索引，后续按需深度分析与增量更新。
- 数据库默认 **SQLite**，可配置切换 MySQL。
- 分析能力覆盖：AST、Symbol Index、Call Graph（CHA/RTA）、CFG、DFG、CPG 基础图、Taint Analysis、Program Slicing，结果支持 JSON / SARIF。

## 架构

```
源码按需获取 → AST 解析 → 符号和类型解析 → 统一 IR
  → Call Graph / CFG / DFG → CPG → Taint Analysis / Program Slicing → 诊断结果
```

| Crate | 职责 |
| --- | --- |
| `cat-cli` | CLI 命令行入口（`code-analysis-tool`） |
| `cat-core` | 全局 ID、错误类型、项目与版本模型、扫描统计、分析完整性记录 |
| `cat-ir` | 统一中间表示：符号、图节点/边、SourceLocation、标准化签名与稳定 MethodKey |
| `cat-source` | Source Resolver（local / remote / hybrid）+ 内容寻址源码缓存 |
| `cat-parser` | Tree-sitter Java AST 封装与位置映射 |
| `cat-java` | Java 语言前端：符号索引、Import Index、CallSite/字段访问提取 |
| `cat-symbol` | Symbol Resolver：类型层次、字段类型、方法绑定、Spring Bean 识别 |
| `cat-callgraph` | CHA / RTA 调用目标解析 |
| `cat-cfg` | 方法级 CFG：基本块、分支/循环/异常控制流、DOT 输出 |
| `cat-dfg` | 方法内定义-使用分析、SSA 版本化、跨方法参数/返回值映射边 |
| `cat-graph` | 统一内存图结构与正/反向遍历 |
| `cat-analysis` | Analysis Scope Manager：范围展开、分析预算、完整性编排 |
| `cat-taint` | 污点分析：Source/Sink/Sanitizer 规则 + Worklist 不动点传播 |
| `cat-slicing` | 程序切片：基于 def-use 依赖图的前向/后向切片 |
| `cat-storage` | SQLite / MySQL Repository、版本管理、调用边与文件哈希持久化 |
| `cat-export` | 诊断结果导出：JSON / SARIF 2.1.0 |

## 构建

需要 Rust 1.75+。macOS 上若 `/usr/bin/gcc` 绑定了过旧的 Xcode SDK，请用 clang 构建：

```bash
CC=clang CFLAGS="-isysroot $(xcrun --show-sdk-path)" cargo build --release
```

## 使用

```bash
# 打印版本
code-analysis-tool version

# 注册项目
code-analysis-tool init --project-id project-001 --name demo --language java

# 全量扫描，建立符号索引与调用图
code-analysis-tool scan \
  --project-id project-001 \
  --source ./workspace \
  --revision abc123 \
  --db ./data/code-analysis.db

# 增量扫描（基于基线版本做文件级失效，支持 Git Diff 变更集）
code-analysis-tool scan \
  --project-id project-001 \
  --source ./workspace \
  --revision def456 \
  --mode incremental \
  --base-revision abc123 \
  --git-diff diff.txt \
  --db ./data/code-analysis.db

# 查询符号
code-analysis-tool query symbols \
  --project-id project-001 --revision abc123 \
  --pattern com.demo --db ./data/code-analysis.db

# 查询调用图
code-analysis-tool query call-graph \
  --project-id project-001 --revision abc123 \
  --function "com.demo.GreeterClient" --db ./data/code-analysis.db

# 现场构建 CFG（DOT 格式）
code-analysis-tool query cfg \
  --method "com.demo.UserService.add" \
  --source ./workspace

# 方法内数据流（定义-使用）
code-analysis-tool query dataflow \
  --method "com.demo.UserService.add" \
  --source ./workspace

# 程序切片（前向/后向）
code-analysis-tool query slice \
  --method "com.demo.UserService.add" \
  --variable c --direction backward \
  --source ./workspace

# 污点分析（JSON 或 SARIF 输出）
code-analysis-tool analyze taint \
  --project-id project-001 \
  --source ./workspace \
  --source-pattern HttpServletRequest.getParameter \
  --sink-pattern Statement.executeUpdate \
  --format sarif

# 项目管理
code-analysis-tool project list --db ./data/code-analysis.db
code-analysis-tool project status \
  --project-id project-001 --db ./data/code-analysis.db
```

## 发布

推送 `v*` tag（如 `git tag v0.1.0 && git push origin v0.1.0`）触发 GitHub Actions，
自动构建 6 个平台的二进制包（Linux x86_64/ARM64 musl 静态、macOS Intel/Apple Silicon、
Windows x86_64/ARM64）并发布 GitHub Release；也可在 Actions 页面手动触发。

## 开发进度

- ✅ 基础框架：Cargo Workspace、CLI、Source Resolver、Java Parser、SQLite 存储
- ✅ AST 与 Symbol Index（Import Index、标准化签名、稳定 MethodKey）
- ✅ Call Graph（CHA/RTA）与 CFG（含异常控制流）
- ✅ DFG（方法内 def-use、SSA 版本化、跨方法参数/返回值映射边）
- ✅ Taint Analysis 与 Program Slicing 基础
- ✅ 增量分析基础（文件哈希对比、Git Diff 变更集、文件级失效）
- 🔜 深度增强：上下文敏感分析、反射/Spring 动态代理建模、方法级失效

## 测试

```bash
cargo test --workspace
```

覆盖单元测试（parser/symbols/callgraph/cfg/dfg/graph/export）与集成测试
（storage 版本生命周期与幂等、source-resolver 编码/穿越防护、fixtures：
basic/inheritance/overload/generics/nested-class/lambda/spring-boot/multi-module）。

## 技术栈

`clap` · `tokio` · `reqwest` · `tree-sitter-java` · `sqlx (sqlite/mysql)` · `serde` · `sha2` · `tracing`

## 许可证

Apache-2.0
