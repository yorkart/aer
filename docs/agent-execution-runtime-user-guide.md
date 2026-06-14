# Agent Execution Runtime 用户使用文档

本文面向准备把 Agent Execution Runtime, 简称 AER, 接入到 agent 或工具执行系统里的使用者。它说明 AER 在系统中的定位、核心概念、常用调用方式，以及如何把命令执行、受管进程、权限审批、文件 diff 和审计记录串起来。

## 概览

AER 是 agent 与本地执行环境之间的一层运行时。它不负责模型推理，也不决定 agent 的调度策略；它负责把 agent 发起的工具执行请求落到可审计、可审批、可观测的 runtime 流程里。

AER 当前提供两类核心执行入口：

- `exec_command`: 执行一个命令，并在本次调用中返回最终结果。
- `spawn_process`: 启动一个受管进程，返回 `process_id`，后续可以继续读取输出、写入 stdin、resize、interrupt 或 terminate。

AER 不引入“前台任务 / 后台任务”作为 runtime 领域概念。是否阻塞等待、是否把某个进程当作异步任务继续追踪，是 agent 层自己的调度决策。runtime 只表达执行事实和资源管理契约。

### 组件定位

```mermaid
flowchart TD
    Model["Model<br/>产生意图和工具调用"] --> Agent["Agent<br/>维护上下文、策略和调度"]
    Agent --> Protocol["aer-protocol<br/>稳定 DTO 和 adapter"]
    Protocol --> Runtime["agent-execution-runtime<br/>组合执行、审批、审计"]
    Runtime --> Execution["aer-execution<br/>Execution 状态和事件"]
    Runtime --> Policy["aer-exec-policy<br/>执行策略评估"]
    Runtime --> Process["aer-process-runtime<br/>本地命令和受管进程"]
    Runtime --> Diff["aer-diff-tracker<br/>Session / Turn diff 聚合"]
    Process --> Sandbox["Codex sandbox / exec server<br/>平台执行约束"]
```

### Agent 协作关系

```mermaid
sequenceDiagram
    participant M as Model
    participant A as Agent
    participant R as AER Runtime
    participant U as User / Approval UI
    participant OS as Local Process

    M->>A: tool call: exec_command / spawn_process / apply_patch
    A->>A: 绑定 session_id 和 turn_id
    A->>R: 发送协议请求
    R->>R: 创建 Execution
    R->>R: 评估 Permission Profile 和 policy
    alt 需要审批
        R-->>A: AwaitingApproval
        A-->>U: 展示命令、权限和原因
        U-->>A: Approved / Denied
        A->>R: resolve_approval
        A->>R: run_approved_command / run_approved_process
    else 允许执行
        R->>OS: 启动命令或受管进程
    end
    OS-->>R: stdout / stderr / exit
    R-->>A: 执行结果、process_id、事件和审计记录
    A-->>M: tool result
```

## 核心概念

### Session

`Session` 表示一次 agent 会话。一个 session 可以包含多个 turn，也可以聚合整个会话中的文件 diff、execution 和进程审计信息。

### Turn

`Turn` 表示一次模型响应或 agent 执行回合。文件变更建议按 turn 记录，这样可以同时回答两个问题：

- 这个 turn 改了什么。
- 整个 session 到目前为止净变更是什么。

### Execution

`Execution` 是 AER 对一次执行请求的审计实体。命令执行、受管进程启动、审批状态流转都会围绕 execution 记录。

常见状态包括：

- `Created`
- `AwaitingApproval`
- `Approved`
- `Running`
- `Completed`
- `Denied`
- `Cancelled`
- `Failed`

### Permission Profile

`PermissionProfileSnapshot` 记录当前请求使用的权限配置。AER 会把它和 `ApprovalMode`、sandbox 请求以及 policy 一起用于执行评估。

### Approval

审批用于把有风险或策略要求确认的执行请求暂停下来。请求进入 `AwaitingApproval` 后，agent 可以把信息展示给用户，再调用 `resolve_approval` 写入审批结果。

### Managed Process

受管进程是由 `spawn_process` 创建、可跨调用继续操作的进程。它会有 `process_id`，并支持：

- `read_process_output`
- `write_stdin`
- `close_stdin`
- `resize_process`
- `interrupt_process`
- `terminate_process`

## 能力边界

AER 负责：

- 创建和维护 execution。
- 评估执行策略和审批需求。
- 执行命令或启动受管进程。
- 记录运行事件、输出和进程审计。
- 提供 session / turn diff 记录能力。
- 提供 runtime snapshot 和可恢复的 execution store snapshot。

Agent 负责：

- 维护模型上下文和 session / turn 语义。
- 把模型 tool call 转成 AER 请求。
- 决定是否等待某个受管进程完成。
- 决定如何向用户展示审批请求。
- 把 tool result 回传给模型。

Model 负责：

- 产生自然语言响应。
- 决定需要调用哪些工具。
- 使用 agent 返回的 tool result 继续推理。

## 快速开始

最小接入通常需要两个 crate：

- `agent-execution-runtime`: runtime 组合层。
- `aer-protocol`: 面向 agent/tool 层的 DTO 和 adapter。

```rust
use aer_protocol::RuntimeProtocolAdapter;
use agent_execution_runtime::AgentExecutionRuntime;

let runtime = AgentExecutionRuntime::default_local()?;
let adapter = RuntimeProtocolAdapter::new(&runtime);
```

如果直接使用 `agent-execution-runtime`，推荐优先使用 handle facade。它会把 `ExecutionId` 和 `ProcessId` 封装在对象里，普通接入方不需要手动拼接各种 id request。

```rust
let command = runtime.exec_command_handle(request)?;
let status = command.handle().status()?;

let spawned = runtime.spawn_process_handle(request)?;
let process = spawned.process.expect("process was spawned");
let output = process.read_output()?;
```

## 执行命令

使用 `exec_command` 执行一次性命令。它适合短生命周期、调用方希望立即拿到 `stdout`、`stderr` 和退出码的场景。

```rust
use aer_protocol::ApprovalMode;
use aer_protocol::ExecCommandRequest;
use aer_execution::CommandRequest;
use aer_execution::ExecutionMode;
use aer_execution::PermissionProfileSnapshot;
use codex_protocol::models::SandboxPermissions;

let command = CommandRequest::new(
    "session-1",
    cwd,
    vec!["/bin/sh".into(), "-c".into(), "printf hello".into()],
    ExecutionMode::NonInteractive,
);

let mut request = ExecCommandRequest::new(
    command,
    PermissionProfileSnapshot::read_only(),
);
request.approval_mode = ApprovalMode::Never;
request.sandbox_permissions = SandboxPermissions::UseDefault;

let response = adapter.exec_command(request)?;
```

返回值是 `ExecCommandResponse`：

- `execution`: 本次执行的审计实体。
- `assessment`: 策略评估结果。
- `runtime`: 实际执行结果。若请求进入审批等待，则为 `None`。

runtime facade 也提供 `exec_command_handle`，返回 `CommandExecution`。它包含原始 execution、策略评估、命令结果，以及可继续查询状态和事件的 `ExecutionHandle`。

## 启动受管进程

使用 `spawn_process` 启动受管进程。它适合需要跨多次 tool call 继续交互的命令，例如 REPL、长时间运行服务、交互式 shell 或需要写 stdin 的程序。

协议层使用 `ProcessSpawnOptions`，runtime 内部对应 `ManagedProcessOptions`。通常 agent 接入时使用协议层 DTO 即可。

```rust
use aer_protocol::ProcessSpawnOptions;
use aer_protocol::ProtocolTerminalSize;
use aer_protocol::SpawnProcessRequest;
use aer_protocol::ManagedProcessMode;

let mut request = SpawnProcessRequest::new(
    command,
    PermissionProfileSnapshot::read_only(),
);
request.approval_mode = ApprovalMode::Never;
request.options = ProcessSpawnOptions {
    mode: ManagedProcessMode::Pipe,
    terminal_size: ProtocolTerminalSize::default(),
};

let response = adapter.spawn_process(request)?;
let process = response.process.expect("process was spawned");
```

runtime facade 也提供 `spawn_process_handle`，返回 `ManagedProcessExecution`。如果进程已启动，`process` 字段会是 `ManagedProcessHandle`，可直接读写输出、终止进程或回到对应 execution。

### Pipe 模式

`ManagedProcessMode::Pipe` 使用普通 stdin/stdout/stderr 管道。它适合非交互式但需要持续读写的进程。

### Pty 模式

`ManagedProcessMode::Pty` 使用伪终端。它适合 shell、交互式 CLI 或依赖终端行为的程序。PTY 模式支持 `resize_process`。

### 读写进程

```rust
use aer_protocol::ProcessIdRequest;
use aer_protocol::WriteStdinRequest;

adapter.write_stdin(WriteStdinRequest {
    process_id: process.id.clone(),
    bytes: b"hello\n".to_vec(),
})?;

let output = adapter.read_process_output(ProcessIdRequest {
    process_id: process.id.clone(),
})?;
```

## 权限与审批

当 policy 或 `ApprovalMode` 要求确认时，AER 会返回 `AwaitingApproval`，且不会立即执行命令。

审批流程通常是：

1. Agent 调用 `exec_command` 或 `spawn_process`。
2. AER 返回 `execution.status == AwaitingApproval`。
3. Agent 展示审批信息给用户。
4. Agent 调用 `resolve_approval`。
5. 如果批准，Agent 调用 `run_approved_command` 或 `run_approved_process`。

使用 handle facade 时，可以直接在 `ExecutionHandle` 上批准或拒绝：

```rust
let handle = pending.handle();
handle.approve(Some("approved by user".to_string()))?;
let completed = runtime.run_approved_command_handle(&handle)?;
```

如果使用 protocol adapter，或需要在进程、线程、RPC 边界上传输请求，再使用 DTO：

```rust
use aer_protocol::ApprovalDecision;
use aer_protocol::ExecutionIdRequest;
use aer_protocol::ResolveApprovalRequest;

adapter.resolve_approval(ResolveApprovalRequest {
    execution_id: pending.execution.id.clone(),
    decision: ApprovalDecision::Approved,
    reason: Some("approved by user".to_string()),
})?;

let completed = adapter.run_approved_command(ExecutionIdRequest {
    execution_id: pending.execution.id,
})?;
```

## 文件变更与 Diff

AER 的 diff 能力用于把文件工具纳入 session / turn 审计。推荐做法是：agent 层把文件编辑工具统一路由到可记录 delta 的执行路径，然后写入 `SessionDiffLedger`。

核心能力来自 `aer-diff-tracker`：

- `SessionDiffLedger`: 管理多个 session 的 diff。
- `TurnId`: 标识一次 turn。
- `DiffSessionId`: 标识 diff 维度下的 session。
- `turn_diff`: 获取某个 turn 的 diff。
- `session_snapshot`: 获取 session 的所有 turn 和净 diff。

测试中的 mock agent harness 已经演示了这种模式：

- 接收 `apply_patch` tool call。
- 调用 `codex_apply_patch`。
- 把返回的 `FileDeltaSet` 写入 `SessionDiffLedger`。
- 按 `session_id` 和 `turn_id` 查询 diff。

## Agent 集成模式

推荐 agent 接入时在 AER 外面保留一个很薄的 tool-call 路由层：

```text
model tool call
  -> agent validates and enriches arguments
  -> RuntimeProtocolAdapter
  -> AER runtime
  -> tool result
  -> model
```

这个路由层建议负责：

- 解析工具名。
- 反序列化 JSON arguments。
- 注入 `session_id`、`turn_id`、`cwd` 和权限快照。
- 对文件工具记录 diff。
- 对审批结果做用户交互。
- 决定是否等待某个受管进程。

AER 不需要知道某个调用在 agent 语义里是“前台”还是“后台”。agent 可以选择：

- 对 `exec_command` 直接等待结果。
- 对 `spawn_process` 立即返回 `process_id`。
- 对 `spawn_process` 轮询直到进程完成，再把结果作为一次 tool result 返回。

## 审计与观测

AER 提供多种查询接口，方便 agent 或上层系统做 UI 展示、日志记录和状态恢复。

常用接口：

- `list_executions`
- `get_execution`
- `execution_events`
- `approval_records`
- `execution_process_records`
- `list_process_records`
- `list_processes`
- `list_terminals`
- `snapshot`
- `execution_store_snapshot`
- `replace_execution_store_snapshot`

`RuntimeSnapshotResponse` 包含：

- `executions`
- `processes`
- `terminals`

如果使用 runtime facade，常用对象是：

- `ExecutionHandle`: 查询 execution 状态、事件、审批记录和进程审计记录。
- `CommandExecution`: `exec_command_handle` 的返回对象，包含命令结果和 execution handle。
- `ManagedProcessHandle`: 读写受管进程、resize、interrupt、terminate，并能回到对应 execution。
- `ManagedProcessExecution`: `spawn_process_handle` 的返回对象，包含 execution handle 和可选进程 handle。

## 错误处理

常见错误类型会通过 `RuntimeError` 返回。接入时建议至少区分以下情况：

- 策略拒绝：execution 通常进入 `Denied`。
- 审批拒绝：`resolve_approval` 后进入 `Denied`。
- 命令执行失败：`exec_command` 返回非零退出码时，execution 进入 `Failed`。
- 进程启动失败：`spawn_process` 返回错误，并将 execution 标记为 `Failed`。
- 进程不存在：读写或终止未知 `process_id` 会失败。
- 非 PTY resize：对 pipe 进程调用 resize 会失败。

## 平台支持

AER 复用了 Codex 的执行和 sandbox 相关实现。平台能力会随底层 sandbox 支持而变化：

- macOS: 支持 seatbelt 相关 sandbox 能力。
- Linux: 支持 Linux sandbox 相关能力。
- Windows: 包含 Windows sandbox 相关模块。

测试中凡是写死 `/bin/sh`、`/bin/echo` 或 Unix shell 语法的集成测试，都会用 `#[cfg(unix)]` 包裹。跨平台接入时，agent 应根据目标平台选择命令解释器和参数。

## 推荐接入流程

### 最小接入

1. 初始化 `AgentExecutionRuntime`。
2. 如果需要稳定 DTO 或跨边界序列化，创建 `RuntimeProtocolAdapter`。
3. 如果直接嵌入 runtime，优先使用 `exec_command_handle` / `spawn_process_handle`。
4. 将命令结果或进程 handle 转成 agent tool result。

### 带审批接入

1. 配置 policy 和 `ApprovalMode`。
2. 当 execution 进入 `AwaitingApproval` 时暂停执行。
3. 展示命令、cwd、权限和审批原因。
4. 用户批准后调用 `run_approved_command` 或 `run_approved_process`。

### 带文件 diff 接入

1. 为 agent session 分配稳定 `session_id`。
2. 每个模型回合分配 `turn_id`。
3. 文件工具执行后记录 `FileDeltaSet`。
4. 展示 turn diff 或 session net diff。

### 带受管进程接入

1. 用 `spawn_process` 启动进程。
2. 保存返回的 `process_id`。
3. 后续 tool call 通过 `process_id` 读写、resize、interrupt 或 terminate。
4. 使用 process audit records 展示输出和退出状态。

## FAQ

### `exec_command` 和 `spawn_process` 怎么选？

如果调用方希望本次调用直接拿到最终结果，用 `exec_command`。如果需要保留进程句柄，后续继续读写或管理，用 `spawn_process`。

### AER 会决定任务是前台还是后台吗？

不会。AER 不建模前台 / 后台任务。agent 决定是否等待，AER 只提供一次性命令执行和受管进程两种执行契约。

### 文件操作为什么建议纳入 AER 周边流程？

这样可以把文件编辑产生的 diff 和 session / turn 绑定起来。上层可以展示“本轮改了什么”和“整个会话净改动是什么”。

### 可以恢复 execution 状态吗？

可以通过 `execution_store_snapshot` 导出，再用 `replace_execution_store_snapshot` 恢复。进程本身是本地运行资源，恢复 store snapshot 不等价于恢复已退出或已丢失的 OS 进程。

### 用户需要直接保存 `ExecutionId` 吗？

通常不需要。直接嵌入 runtime 时，优先保存 `ExecutionHandle` 或由上层 session 管理自己的引用关系。`ExecutionId` 仍然是稳定关联键，适合高级审计、序列化 DTO、snapshot 和跨进程恢复场景。

### mock agent harness 的作用是什么？

它用于模拟真实 agent 的工具调用路径：按 tool name 路由、解析 JSON 参数、绑定 turn、记录 diff，并串起审批、命令执行和受管进程。它不是模型推理仿真，而是集成 AER 能力的测试支架。
