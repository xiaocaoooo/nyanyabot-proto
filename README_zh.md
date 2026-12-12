# nyanyabot-proto

**NyaNyaBot** 的共享 gRPC 协议与 Rust 插件运行时。

本 crate 是宿主进程与插件进程之间契约的唯一权威来源。它是独立仓库，由宿主以及每一个插件
crate 以**路径依赖**的方式引用，因此双方编译时使用的是完全相同的生成桩代码和完全相同的运行时
辅助设施。

本 crate 提供：

- `nyanyabot.plugin.v1` 包的 `.proto` 定义，位于
  [`proto/nyanyabot/plugin/v1/plugin.proto`](proto/nyanyabot/plugin/v1/plugin.proto)；
- tonic/prost 生成的客户端与服务端，构建期使用内置（vendored）`protoc` 生成，无需系统安装
  `protoc`，以 `nyanyabot_proto::pb` 形式暴露；
- 插件侧运行时：`Plugin` trait、`run_plugin` / `run_plugin_with_host`，以及 readiness 握手；
- 插件侧看到的宿主：`HostClient`；
- 共享的纯 Rust 类型（`Descriptor`、`CommandMatch`、`HandleResult`、`StructuredError`、
  `Readiness`），以及围绕 `x-nyanyabot-token` metadata 键的共享鉴权辅助函数。

本 crate 有意**不包含任何机器人业务逻辑** —— 没有 OneBot 处理，没有命令注册表，没有持久化。
这里的一切只涉及协议、传输引导与鉴权。

英文版本：[README.md](README.md)。

## 内容一览

| 领域 | 提供内容 | 源码位置 |
|------|----------|----------|
| Proto | `nyanyabot.plugin.v1` 包，两个服务，全部消息 | `proto/nyanyabot/plugin/v1/plugin.proto` |
| 代码生成 | tonic 服务端 + 客户端、`prost` 消息，重导出为 `pb` | `build.rs`、`src/lib.rs` |
| `PluginService` | `Describe`、`Configure`、`Invoke`、`Handle`、`Status`、`AttachHost`、`Shutdown` | `src/plugin_runtime.rs` |
| `HostService` | `CallOneBot`、`CallDependency`、`GetStats`、`ReportCommandProgress` | `src/host_client.rs` |
| 插件运行时 | `Plugin` trait、`PluginServerState`、`run_plugin`、`run_plugin_with_host` | `src/plugin_runtime.rs` |
| Readiness | `Readiness`、`PROTOCOL_VERSION`、`generate_token`、`write_readiness` | `src/readiness.rs` |
| 鉴权 | `TOKEN_METADATA_KEY`、`TokenInterceptor`、`extract_token`、`require_token` | `src/auth.rs` |
| 类型 | `Descriptor` 及各监听器描述结构、`CommandMatch`、`HandleResult` | `src/types.rs` |
| 错误 | `ErrorCode`、`StructuredError` 及与 protobuf 的相互转换 | `src/error.rs` |

相关符号都在 crate 根（`src/lib.rs`）完成了重导出，因此可以直接写
`use nyanyabot_proto::{Descriptor, Plugin, StructuredError, run_plugin_with_host}`，无需关心模块
路径。

## 版本与协议兼容性约定

存在**两个互相独立的版本号**，不要混淆：

| 版本 | 取值 / 位置 | 用途 |
|------|-------------|------|
| 线协议版本 | `PROTOCOL_VERSION = "nyanyabot.plugin.v1"`（`src/readiness.rs`） | 运行时兼容性门禁，在 readiness 行中交换 |
| crate 版本 | `version = "0.1.0"`（`Cargo.toml`） | 仅 Cargo 元数据，运行时不做校验 |

代码实际强制的兼容性规则：

1. 插件在 readiness JSON 中输出 `protocol_version`。宿主先用 `Readiness::validate` 校验，再与自身
   的 `PROTOCOL_VERSION` 常量比较；任何不一致都会以 `protocol mismatch: got X want Y` 中止加载
   （见 `nyanyabot` crate 中 `src/pluginhost/process.rs` 的 `start_plugin_process`）。
2. 协议包名在必须保持一致的三处分别是：proto 的 `package` 声明（`nyanyabot.plugin.v1`）、文件路径
   （`proto/nyanyabot/plugin/v1/`）、以及 `PROTOCOL_VERSION`。
3. `publish = false`（`Cargo.toml`），本 crate 永不进入 crates.io。宿主与插件始终针对同一个 git
   checkout 构建，这使绝大多数协议偏差在编译期就暴露。上述运行时校验是为**预编译的插件二进制**
   准备的，那是唯一一种双方可能真正不一致的场景。
4. `Descriptor` 及其子结构均未设置 `serde(deny_unknown_fields)`（`src/types.rs`），因此较新插件
   产出的 descriptor JSON 在较旧宿主上依然可以解析，未知键会被丢弃。真正的兼容性界面是 Rust 类型
   所要求的字段（见[关键 Rust 类型](#关键-rust-类型)）。

修改协议的实践规则：

- 新增可选 proto 字段、新增 descriptor 键是**兼容的**：proto3 会忽略线上未知字段，
  `#[serde(default)]` 覆盖了 descriptor 中缺失的键。新增 `ErrorCode` 取值同样是线上兼容的，但尚不
  认识该取值的接收端会把它降级为 `Internal`，而不是拒绝调用。
- 重命名字段、修改字段的类型或语义、删除字段、改变 `bytes`-as-JSON 负载的结构，都是**破坏性变更**：
  请新建 `proto/nyanyabot/plugin/v2/`，提升 `PROTOCOL_VERSION`，并让宿主与插件从同一个 commit 重新
  构建。
- 线上取值 `ERROR_CODE_UNSPECIFIED`（Rust：`pb::ErrorCode::Unspecified`）不是业务结果：它会转换为
  `ErrorCode::Internal`（`src/error.rs`），任何接收端无法识别的数值码同样如此。


## 传输编码约定

绝大多数负载字段是承载 **UTF-8 JSON** 的 `bytes`，因此业务结构增长时双方都无需修改 proto 定义。
控制类数据保持强类型。

| 字段 | 编码形式 | 权威 Rust 类型 |
|------|----------|----------------|
| `DescribeResponse.descriptor_json` | JSON 对象 | `Descriptor` |
| `ConfigureRequest.config_json` | JSON 对象（非对象会被拒绝） | `serde_json::Value` |
| `InvokeRequest.params_json`、`InvokeResponse.result_json` | 任意 JSON 值 | `serde_json::Value` |
| `HandleRequest.event_raw_json` | 原始 OneBot 事件 JSON，或宿主合成的 cron 事件 | `serde_json::Value` |
| `HandleResponse.result_json` | JSON 对象 | `HandleResult` |
| `CallOneBotRequest.params_json`、`CallOneBotResponse.response_json` | 任意 JSON 值 / OneBot API 响应 JSON | `serde_json::Value` |
| `CommandMatch`、`StructuredError`、`GetStatsResponse`，以及全部 `*_id` / `*_addr` / `token` / `stage` 字段 | protobuf 强类型字段 | 生成的 `pb` 类型 + `CommandMatch`、`StructuredError` |

空 `bytes` 与 JSON `null` 并不等价，运行时对其做了刻意的归一化处理：

- `params_json` / `event_raw_json` 为空 → `Value::Null`（`parse_json_value`，`src/plugin_runtime.rs`）。
- `config_json` 为空**或**为 `null` → `{}`；其它任何非对象结构 → `Status::invalid_argument`
  （`parse_json_object`，`src/plugin_runtime.rs`）。
- 这些字段中出现非法 JSON → `Status::invalid_argument`，并携带 `serde_json` 的错误信息。

## RPC 方法参考

### PluginService（由插件实现）

由 `run_plugin` / `run_plugin_with_host` 代为服务。每个处理方法都在做任何工作之前先校验插件
token，因此未通过鉴权的调用根本不会进入你的 `Plugin` 实现。

| RPC | 请求 → 响应 | 作用 |
|-----|-------------|------|
| `Describe` | `DescribeRequest` → `DescribeResponse` | 以 JSON 返回插件清单 |
| `Configure` | `ConfigureRequest` → `ConfigureResponse` | 下发插件的生效配置 |
| `Invoke` | `InvokeRequest` → `InvokeResponse` | 调用导出方法（插件间 API） |
| `Handle` | `HandleRequest` → `HandleResponse` | 投递事件、命中命令或定时触发 |
| `Status` | `StatusRequest` → `StatusResponse` | 自由格式的健康状态字符串 |
| `AttachHost` | `AttachHostRequest` → `AttachHostResponse` | 把宿主地址与宿主 token 交给插件 |
| `Shutdown` | `ShutdownRequest` → `ShutdownResponse` | 请求插件释放资源 |

`src/plugin_runtime.rs` 中实现的字段级语义：

- **`Describe`** —— 调用 `Plugin::descriptor`，用 `ensure_descriptor_arrays` 归一化，缓存
  `descriptor.plugin_id`，再序列化进 `descriptor_json`。宿主会拒绝 `plugin_id` 为空或全空白的插件。
- **`Configure`** —— `config_json` 必须能解码为 JSON 对象；该对象原样传给 `Plugin::configure`
  （本 crate 不做 schema 校验；宿主在发送前已完成全局模板变量替换）。
- **`Invoke`** —— `method` 对应 `Descriptor.exports` 中的一项。`caller_plugin_id` 由**宿主填写**，
  `src/plugin_runtime.rs` 只是原样透传，插件必须把任何自带取值视为不可信（见 proto 中
  `InvokeRequest.caller_plugin_id` 的注释）。业务失败**带内传递**：设置 `InvokeResponse.error` 且
  `result_json` 为空，RPC 本身返回 gRPC `OK`。
- **`Handle`** —— `listener_id` 是声明的 `CommandListener` / `EventListener` / `CronListener` 的
  `id`。命令分发时 `match` 存在，事件与定时触发时缺失（`None`）。`trace_id` 是宿主的单次调用关联
  id；通过 `ReportCommandProgress` 回传即可把工作量归属到该命令。响应的 `result_json` 是序列化后的
  `HandleResult`。
- **`Status`** —— 该字符串由宿主原样呈现，`Plugin::status` 是插件汇报需要人阅读信息的场所。
- **`AttachHost`** —— `host_addr` 是宿主的 `127.0.0.1:port` 形式 `HostService` 端点，`token` 是签发给
  该插件的宿主 token，`plugin_id` 是宿主为该 token 绑定的身份。运行时会立即建立 `HostClient`，写入
  共享槽位，并把连接失败映射为 `Status::unavailable`。非空的 `plugin_id` 会覆盖缓存的 descriptor id。
- **`Shutdown`** —— 调用 `Plugin::shutdown` 后返回。它**不会**终止进程：`run_plugin_with_host` 会继续
  服务。宿主在本调用返回后杀死子进程，因此请把 `shutdown` 理解为「刷写并释放」，不要在里同步等待
  长耗时 join。


### HostService（由宿主实现）

实践中插件经由 `HostClient` 访问它，`HostClient` 会自动附加宿主 token；若自行拼装
`HostServiceClient`，则该 token 需要你亲手附加。宿主端的实现位于 `nyanyabot` crate
（`src/pluginhost/host_service.rs`）。

| RPC | 请求 → 响应 | 作用 |
|-----|-------------|------|
| `CallOneBot` | `CallOneBotRequest` → `CallOneBotResponse` | 经宿主连接执行 OneBot 11 动作 |
| `CallDependency` | `CallDependencyRequest` → `CallDependencyResponse` | 调用另一个插件的导出方法 |
| `GetStats` | `GetStatsRequest` → `GetStatsResponse` | 读取宿主全局流量计数 |
| `ReportCommandProgress` | `ReportCommandProgressRequest` → `ReportCommandProgressResponse` | 告知宿主某命令已实际生效 |

- **`CallOneBot`** —— `action` 是 OneBot 动作名，`params_json` 是其参数，`self_id` 选择账号（插件
  不关心时传 0），`trace_id` 与触发它的 `Handle` 关联。响应是原始 OneBot API JSON。当 `trace_id`
  非空时，宿主把该次调用计入插件归属的流量；`trace_id` 为空则刻意跳过这一统计。
- **`CallDependency`** —— `target_plugin_id` + `method` + `params_json`。宿主先从 token 解析出调用方，
  然后逐项门禁：调用方已启用、目标已启用、依赖已声明在调用方的 `Descriptor.dependencies` 中、方法
  存在于目标的 `exports` 中。每一项拒绝都以 `StructuredError` **带内**返回，因此插件看到的是普通的
  `Err(StructuredError)`，而不是传输层错误。空 `result_json` 解码为 `Value::Null`。
- **`GetStats`** —— `recv_count` / `sent_count` 是宿主全局计数器，`start_time` 为 RFC3339，而
  `uptime` 是宿主渲染的**展示用字符串**（例如 `1分34秒`），并非机器可读的时长。需要数值时请自行由
  `start_time` 计算。按插件细分的计数不包含在本 RPC 中。
- **`ReportCommandProgress`** —— `stage` 会被宿主 trim 并转小写，且必须是 `"effective"`，其它取值返回
  `Status::invalid_argument`；`trace_id` 为空同样被拒绝。`HostClient::report_command_effective` 是发送
  该阶段的封装方法。进度归属于 token 绑定的调用方身份，因此插件无法冒领其它插件的命令。它用于驱动
  宿主侧回应（例如表情回执），而无需发送任何消息。


## 关键 Rust 类型

以下全部是普通 serde 结构体，它们产出的 JSON 就是线上传输的内容。

### `Descriptor`（`src/types.rs`）

| 字段 | JSON 中是否必填 | 说明 |
|------|-----------------|------|
| `name`、`plugin_id`、`version`、`author`、`description` | 是 | 未加 `serde(default)`；缺任何一个都会导致宿主解析 descriptor 失败。`plugin_id` 必须非空白。 |
| `dependencies` | 否（`#[serde(default)]`） | 本插件可通过 `CallDependency` 调用的插件 id；未声明的目标会被拒绝。 |
| `exports` | 否 | `ExportSpec { name, description, params_schema, result_schema }`，即 `Invoke` 的暴露面。schema 为 JSON Schema 对象，默认 `{}`。 |
| `config` | 否（`Option`） | `ConfigSpec { version, description, schema, default }`，驱动宿主 WebUI 的配置编辑器。 |
| `commands` | 否 | `CommandListener { name, id, description, pattern, match_raw, handler }` |
| `events` | 否 | `EventListener { name, id, description, event, handler }` |
| `crons` | 否 | `CronListener { name, id, description, schedule, handler }` |

- `pattern` 由宿主编译为正则表达式，且匹配对象是**已经剥掉配置命令前缀**之后的文本。设置
  `match_raw: true` 可改为匹配原始消息文本，而不是抽取出的纯文本 content。
- `schedule` 是 cron 表达式字符串，宿主使用 `cron` crate（`Schedule::from_str`）解析；仓库内置示例
  插件使用 6 段形式 `0 * * * * *`。
- `handler` 是你自己的 `Plugin::handle` 用来区分监听器的名字；`HandleRequest` 中的 `listener_id` 是
  监听器的 `id`。
- `ensure_descriptor_arrays(&mut descriptor)` 负责归一化 WebUI 依赖的结构：把 `params_schema` /
  `result_schema` 强制为对象，并在缺失时为 `config.schema` / `config.default` 填入 `{}`。
  `Descriptor::to_json_bytes` 与 `Descriptor::from_json_bytes` 都会执行它，`Describe` 处理路径还会再
  执行一次，因此手工构造的 descriptor 不会漏出 `null` 的 schema 字段。

### `CommandMatch`（`src/types.rs`）

| 字段 | 含义 |
|------|------|
| `full` | 整个正则匹配（捕获组 0）。 |
| `groups` | 从索引 1 开始的位置捕获组；未参与的组以空字符串占位。 |

由宿主生成，插件不生成。宿主的正则同样会捕获命名组，但线上只暴露位置组，因此命名组请按位置顺序读取。

### `HandleResult`（`src/types.rs`）

仅一个字段 `handled: bool`，默认 `false`。构造辅助方法为 `HandleResult::handled()` 与
`HandleResult::ignored()`。

只有当本次调用确实做了事情时才返回 `handled: true`。软过滤、冷却、以及「发现其实不归我管」这类路径
必须返回 `false`，因为宿主会把该标志用于命令回执收尾与链路统计。对空操作返回 `true` 会让宿主对一个
什么都没做的命令给出回应。

### `Readiness`（`src/readiness.rs`）

握手记录，详见 [readiness 协议与 stdout 约束](#readiness-协议与-stdout-约束)。

### `Plugin`（`src/plugin_runtime.rs`）

与 `PluginService` 的每个 RPC 一一对应，且 JSON 已解码完成：

```rust
async fn descriptor(&self) -> Result<Descriptor, StructuredError>;
async fn configure(&self, config: Value) -> Result<(), StructuredError>;
async fn invoke(&self, method: &str, params: Value, caller_plugin_id: &str)
    -> Result<Value, StructuredError>;
async fn handle(&self, listener_id: &str, event_raw: Value,
    match_data: Option<CommandMatch>, trace_id: &str)
    -> Result<HandleResult, StructuredError>;
async fn status(&self) -> Result<String, StructuredError>;
async fn shutdown(&self) -> Result<(), StructuredError>;
```

该 trait 要求 `Send + Sync + 'static` 且是对象安全的（运行时保存的是 `Arc<dyn Plugin>`）。
`PluginServerState` 就是 `PluginService` 的实现，内部包装了你的 `Arc<dyn Plugin>`、其 token、宿主
客户端槽位以及缓存的 `plugin_id`。


## 鉴权模型

只有一个 metadata 键，但**每个插件进程持有两个互相独立的 token**，方向尤其重要：

| token | 生成方 | 传递载体 | 注入方 | 校验方 |
|-------|--------|----------|--------|--------|
| **插件 token** | 插件，在 `run_plugin_with_host`（`src/plugin_runtime.rs`）中经 `generate_token` 生成 | stdout 上的 readiness 行 | 宿主，对其 `PluginServiceClient` 使用 `TokenInterceptor` | 每个 `PluginService` 处理方法开头的 `require_token` |
| **宿主 token** | 宿主，为每个插件实例单独签发 | `AttachHostRequest.token` | `HostClient`，使用 `TokenInterceptor` | 宿主的 `HostService`，把 token 反查为 `plugin_id` |

- 键名为 `TOKEN_METADATA_KEY = "x-nyanyabot-token"`（`src/auth.rs`）。
- `require_token`（`src/auth.rs`）区分两种失败：metadata 缺失时返回 `unauthenticated` 且描述为
  `"missing plugin token"`；存在但不匹配时描述为 `"invalid plugin token"`。`tests/handshake.rs`
  断言了未带 token 的 `Describe` 会在任何插件代码执行之前以 `tonic::Code::Unauthenticated` 失败。
- 若 token 无法表示为 ASCII metadata，`TokenInterceptor` 会让调用直接失败并返回
  `Status::internal("invalid auth token metadata")`。`generate_token` 产出的是小写十六进制，永远合法
  —— 若要换成自己生成的密钥，请先确认这一点。
- **调用方身份不由自己声明。** 宿主维护一张 `token -> plugin_id` 映射，在插件加载时写入，并在每个
  `HostService` 请求上据此解析调用方。插件无法冒充另一个插件；`Invoke` 的 `caller_plugin_id` 也是宿主
  依据该绑定填入的，绝不取自插件自带数据。
- token 按进程、按实例划分：宿主为它加载的每个插件 id 现签一个宿主 token，并在插件停止时解绑。任何
  内容都不会跨重启持久化。
- **仅回环地址。** 插件绑定 `127.0.0.1:0`，宿主的 `HostService` 也绑定 `127.0.0.1:0`；没有 TLS，也
  不支持远程插件。能够访问该端口的本机进程处于你的信任边界之内。

## readiness 协议与 stdout 约束

`run_plugin_with_host` 按以下顺序执行（`src/plugin_runtime.rs`）：

1. 生成 32 字节随机 token，十六进制编码为 64 字符（`generate_token`）；
2. 在 `127.0.0.1:0` 上绑定 TCP 监听器并读回分配到的端口；
3. 向 stdout 写入**恰好一行** readiness 并 flush（`write_readiness`）；
4. 向 **stderr** 输出 `plugin listening on ... protocol=...`；
5. 在该监听器上持续服务 `PluginService`，直到进程结束。

该行是一个紧凑的单行 JSON 对象，周围不得有任何其它文本：

```json
{"protocol_version":"nyanyabot.plugin.v1","addr":"127.0.0.1:41237","token":"<64 hex chars>"}
```

| 字段 | `Readiness::validate` 执行的校验 |
|------|-----------------------------------|
| `protocol_version` | 必须与 `PROTOCOL_VERSION` 完全相等 |
| `addr` | 必须非空白；实际形如 `127.0.0.1:port` |
| `token` | 必须恰好是 64 个 ASCII 十六进制字符（32 字节） |

### stdout 是控制信道，不是日志出口

**宿主只从插件的 stdout 读取一行 —— 第一行 —— 并将其解析为 readiness。** stdout 上的其它每一个字节
都会破坏握手，故障表现为 `plugin closed stdout before readiness` 或 serde 解析错误，而插件进程本身
完全健康，只是无法被读取。

因此：

- 禁止 `println!`、`print!`、`write!(std::io::stdout(), ..)`，以及默认输出到 stdout 的第三方日志库。
  写入 stderr 的形式都是正确的：`eprintln!`、`eprint!`、`writeln!(std::io::stderr(), ..)`。（`dbg!`
  写往 stderr，因此不会破坏握手 —— 但也不要把带上线。）
- 使用**默认 writer 的 `tracing_subscriber` 会写 stdout**，从而破坏握手。必须把它固定到 stderr，
  仓库内置插件正是这样做的：

  ```rust
  tracing_subscriber::fmt()
      .with_env_filter(
          EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
      )
      .with_writer(std::io::stderr)
      .init();
  ```

- panic 信息写往 stderr，这一点安全，但它通常意味着监听器根本没绑定成功，宿主会等到超时才失败。
- 不要缓冲 readiness 行。`write_readiness` 会锁住 stdout、写入并 flush；请在任何耗时工作之前调用它
  （或调用 `run_plugin*`），因为宿主只等待 `10s`。
- 不要向 stdout 打印 banner、版本串或启动耗时。宿主会把 stderr 的每行加上 `[plugin] ` 前缀转发到它
  自己的 stderr，所以 stderr 既可见又是正确去处。
- 若确需自行书写握手，请使用 `Readiness::to_json_line` 配合 `write_readiness`，或用
  `Readiness::new(addr, token)` 构造（它会自动填好 `protocol_version`）。绝不要手写这段 JSON。


## 插件侧接入

把本 crate 加为路径依赖（见[下文](#作为路径依赖)），实现 `Plugin`，然后调用两个入口之一：

| 入口 | 适用场景 |
|------|----------|
| `run_plugin(plugin)` | 插件完全不需要回调宿主 |
| `run_plugin_with_host(plugin, host)` | 插件需要 `HostClient` —— 把 `Arc<RwLock<Option<HostClient>>>` 槽位与你的结构体共享 |

`run_plugin` 严格等价于 `run_plugin_with_host` 配一个私有、取不到的槽位，因此将来可能需要宿主的插件
应当直接用第二种形式起步。

```rust
use std::sync::Arc;

use async_trait::async_trait;
use nyanyabot_proto::{
    CommandListener, CommandMatch, Descriptor, HandleResult, HostClient, Plugin, StructuredError,
    run_plugin_with_host,
};
use serde_json::{Value, json};
use tokio::sync::RwLock;

struct MyPlugin {
    host: Arc<RwLock<Option<HostClient>>>,
}

#[async_trait]
impl Plugin for MyPlugin {
    async fn descriptor(&self) -> Result<Descriptor, StructuredError> {
        Ok(Descriptor {
            name: "My Plugin".into(),
            plugin_id: "external.my-plugin".into(),
            version: "0.1.0".into(),
            author: "you".into(),
            description: "example plugin".into(),
            commands: vec![CommandListener {
                name: "ping".into(),
                id: "external.my-plugin.ping".into(),
                description: "pong".into(),
                pattern: "^ping$".into(),
                match_raw: false,
                handler: "ping".into(),
            }],
            ..Default::default()
        })
    }

    async fn configure(&self, _config: Value) -> Result<(), StructuredError> {
        Ok(())
    }

    async fn invoke(
        &self,
        method: &str,
        _params: Value,
        _caller: &str,
    ) -> Result<Value, StructuredError> {
        Err(StructuredError::not_found(format!("no method {method}")))
    }

    async fn handle(
        &self,
        listener_id: &str,
        _event: Value,
        _matched: Option<CommandMatch>,
        trace_id: &str,
    ) -> Result<HandleResult, StructuredError> {
        if listener_id != "external.my-plugin.ping" {
            return Ok(HandleResult::ignored());
        }
        // 从槽位里把 client 克隆出来：HostClient 的方法签名是 &mut self，
        // 没有必要在 await 期间持有读锁。
        if let Some(mut host) = self.host.read().await.clone() {
            let _ = host
                .call_onebot(
                    "send_msg",
                    &json!({"message": [{"type": "text", "data": {"text": "pong"}}]}),
                    0,
                    trace_id,
                )
                .await;
            let _ = host.report_command_effective(trace_id).await;
        }
        Ok(HandleResult::handled())
    }

    async fn status(&self) -> Result<String, StructuredError> {
        Ok("OK".into())
    }

    async fn shutdown(&self) -> Result<(), StructuredError> {
        Ok(())
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    // 日志必须走 stderr：stdout 只承载 readiness 那一行。
    let host = Arc::new(RwLock::new(None));
    let plugin = Arc::new(MyPlugin { host: host.clone() });
    run_plugin_with_host(plugin, host).await
}
```

实践中真正要紧的几点：

- 在 `AttachHost` 成功之前，槽位是 `None`。`Handle` 通常在 attach 之后才到达，但如果插件在
  `configure` 阶段就派生后台任务，就必须处理槽位为空的情况。
- `HostClient` 的每个方法都是 `&mut self`；该句柄是 `Clone` 的，所以请按上面的方式从锁里克隆出来
  使用，而不是跨网络 await 持有写锁。
- 只有在确有兜底路径时才可以忽略 `HostClient` 的错误：传输层失败会被报告为 `ErrorCode::Internal`，
  与宿主真实故障无法区分（见[错误模型](#错误模型)）。
- 宿主可能为多个配置的插件 id 启动同一个可执行文件，并用它请求的 id 覆盖 descriptor 的 `plugin_id`。
  插件内部不要假设「一个进程只有一个插件」，请从 `AttachHost.plugin_id` 读取自己的身份。
- `PluginService` 的请求是并发处理的，因此不要依赖多个 `Handle` 调用之间的顺序。每当插件配置或全局
  配置被保存时，宿主都会重新推送 `Configure`（其 Web 处理层会调用 `reconfigure_plugin` /
  `reconfigure_all`），所以 `configure` 必须幂等。


## 宿主侧接入

本 crate **不**提供宿主实现；宿主实现位于 `nyanyabot` crate。本 crate 提供给宿主的是生成的
`HostServiceServer` / `PluginServiceClient` 桩、共享类型，以及鉴权原语。宿主必须：

1. 为所有插件在 `127.0.0.1:0` 上绑定一个共享的 `HostService`；
2. 以 stdout、stderr 均重管道的方式拉起插件可执行文件；
3. 读取 stdout 第一行，依次 `Readiness::parse_line`、`validate`，并比较 `protocol_version`；
4. 用 `PluginServiceClient::with_interceptor(channel, TokenInterceptor::new(&readiness.token))` 连接；
5. 依次调用 `Describe`，再 `AttachHost { host_addr, token, plugin_id }`，再 `Configure`；
6. 停止时先调用 `Shutdown`，再杀死子进程；
7. 对每个 `HostService` 请求都从 token 推导调用方身份，绝不从请求字段推导。

对宿主以及宿主侧测试，有用的部分如下：

| 项目 | 作用 |
|------|------|
| `PluginServiceClient` + `TokenInterceptor` | 驱动一个插件进程 |
| `HostServiceServer` | 服务回调 API |
| `Descriptor::from_json_bytes` | 解码 `Describe` 输出并附带归一化 |
| `ensure_descriptor_arrays` | 归一化你手工构造的 descriptor |
| `generate_token` | 签发宿主 token（32 随机字节，小写十六进制） |
| `extract_token` | 在 `HostService` 处理方法中读取 `x-nyanyabot-token` |
| `PROTOCOL_VERSION` | 需要比对的目标值 |
| `StructuredError::to_pb` / `from_pb` | 让业务错误经由 `*_error` 字段往返 |

`plugin_runtime::serve_plugin_for_test`（需写模块路径，未在 crate 根重导出）会在进程内于
`127.0.0.1:0` 启动一个 `PluginService`，返回 `(addr, token, JoinHandle)`。它完全跳过 readiness 行，
因此宿主测试无需拉起子进程即可覆盖 RPC 表面 —— 这也正是它没有进入公开重导出的原因。

## 错误模型

`StructuredError { code: ErrorCode, message: String }`（`src/error.rs`）是业务错误类型。其 `Display`
渲染为 `CODE: message`（例如 `NOT_FOUND: no method ping`），构造函数会 trim 消息。业务码为
`FORBIDDEN`、`NOT_FOUND`、`INVALID_PARAMS`、`INTERNAL`（见 `ErrorCode::as_str`），`from_str_loose`
会把任何未知或格式错误的字符串映射为 `Internal`。

业务错误通过**两条不同的通道**抵达调用方，这个差异在生成的客户端上直接可见：

| `ErrorCode` | gRPC `Status`（带外通道） | 带内通道 |
|-------------|---------------------------|----------|
| `Forbidden` | `PermissionDenied` | `InvokeResponse.error`、`CallDependencyResponse.error` |
| `NotFound` | `NotFound` | 同上 |
| `InvalidParams` | `InvalidArgument` | 同上 |
| `Internal` | `Internal` | 同上 |

- `Describe`、`Configure`、`Handle`、`Status`、`Shutdown` 走 `status_from_structured`
  （`src/plugin_runtime.rs`）：业务码变成 gRPC status，响应体为空。
- `Invoke` 与 `CallDependency` 返回 gRPC `OK` 并设置 `error`，因为它们的负载是「一个值」而不是
  「成功与否」。`HostClient::call_dependency` 与宿主的 `Invoke` 客户端都会先检查 `error` 字段，并把它
  还原为 `Err(StructuredError)`。
- 其余情形属于传输层，且**有损**：`HostClient` 会把失败的 gRPC 调用转换为
  `StructuredError::internal(status.to_string())`，宿主对其 `PluginService` 调用也同样处理。插件若看到
  `INTERNAL` 且消息中含 `status: Unauthenticated` 或 `transport error`，那实际上是鉴权或连通性问题，
  不是业务拒绝。请只在诊断时读取消息文本，绝不要据此分支。
- 对端发来非法 JSON 属于传输层的 `Status::invalid_argument`，不是 `StructuredError`；`AttachHost` 连接
  失败是 `Status::unavailable`。
- `pb::ErrorCode::Unspecified` 在转换中从不保留：它会变成 `Internal`
  （`impl From<pb::ErrorCode> for ErrorCode`），未知数值码也一样（`StructuredError::from_pb`）。


## 构建与代码生成

生成发生在 `build.rs`：`prost-build` + `tonic-build` 使用 `protoc-bin-vendored` 编译
`proto/nyanyabot/plugin/v1/plugin.proto`，随后 `src/lib.rs` 通过
`tonic::include_proto!("nyanyabot.plugin.v1")` 把结果引入为 `nyanyabot_proto::pb`。源码树里不会生成
任何文件，因此没有需要手工重跑的步骤，也不存在会漂移的提交物。服务端与客户端桩**都**会生成
（`.build_server(true).build_client(true)`），这正是同一个 crate 能同时服务两侧的原因。

需要较新的 Rust 工具链：本 crate 使用 `edition = "2024"`。

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

测试规模是刻意保持小的 —— 握手、鉴权门禁、JSON 与错误转换才是会静默崩坏的部分：5 个单元测试
（`src/auth.rs`、`src/error.rs`、`src/readiness.rs`）与 1 个集成测试（`tests/handshake.rs`，它断言
`Describe` 无 token 时为 `Unauthenticated`、带 token 时正常工作）。

本仓库既没有 `[workspace]` 段，也不属于任何父工作区，因此它自己就是 Cargo 工作区根，`--workspace`
与默认行为等价。`Cargo.lock` 已纳入版本控制；若希望构建在它需要改写时直接失败，请加上 `--locked`。

## 作为路径依赖

本 crate 不发布（`publish = false`），且当前各工作区都以并列目录路径引用它：

```text
parent/
  nyanyabot-proto/
  NyaNyaBot/
  <插件 crate 或插件工作区>/
```

```toml
[dependencies]
nyanyabot-proto = { path = "../nyanyabot-proto" }
```

在 Cargo 工作区中，请在 `[workspace.dependencies]` 里声明一次，再在各成员中用
`nyanyabot-proto = { workspace = true }` 继承 —— `nyanyabot` 工作区正是这样为它的宿主与内置插件
crate 引入依赖的。

插件还需要 `async-trait`、`serde_json`，以及带 `rt` 与 `macros` feature 的 `tokio` 运行时；本 crate
不重导出这些依赖的内容，请直接自行声明。

## 相关仓库

- [NyaNyaBot](https://github.com/xiaocaoooo/NyaNyaBot) —— 宿主进程：WebUI、插件管理器、`HostService`
  实现、分发器，以及内置插件 crate（`nyanyabot-plugin-echo`、`-cron`、`-configdump`、
  `-builtin-status`），它们是本文所有内容的参考范例。
- [NyaNyaBotConnect](https://github.com/xiaocaoooo/NyaNyaBotConnect) —— 客户端侧协议桥：以自定义加密
  协议连接宿主，并向下暴露 OneBot / Milky / Satori 端点。它是同一系统的并列组件，且**刻意不**依赖本
  crate —— 其中没有任何部分使用 `nyanyabot.plugin.v1`。

## 许可

MIT，见 `Cargo.toml` 的 `license` 字段。本 crate 属于内部工具：`publish = false` 意味着它以源码形式被
消费，`license` 字段记录的是许可意图，而非一次 crates.io 发布。

