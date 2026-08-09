# nyanyabot-proto

**NyaNyaBot** 的共享 gRPC 协议与 Rust 插件运行时。

本 crate 定义 `nyanyabot.plugin.v1`，通过 tonic/prost（内置 vendored `protoc`）生成客户端/服务端，并提供宿主与插件进程共用的运行时辅助代码。

**不包含**任何 AmiaBot 业务逻辑。

## 内容

| 模块 | 说明 |
|------|------|
| Proto | `proto/nyanyabot/plugin/v1/plugin.proto` |
| `PluginService` | `Describe`、`Configure`、`Invoke`、`Handle`、`Status`、`AttachHost`、`Shutdown` |
| `HostService` | `CallOneBot`、`CallDependency`、`GetStats` |
| 运行时 | `Plugin` trait、`HostClient`、`run_plugin` / `run_plugin_with_host` |
| 鉴权 | stdout readiness JSON、`x-nyanyabot-token` metadata |
| 错误 | 业务码：`FORBIDDEN`、`NOT_FOUND`、`INVALID_PARAMS`、`INTERNAL` |

不透明业务数据（Descriptor、配置、OneBot 参数、事件、Invoke 参数/返回值）以 UTF-8 JSON `bytes` 透传；命令匹配、协议版本、统计与结构化错误使用 protobuf 强类型字段。

## 本机插件模型

1. 插件监听 `127.0.0.1:0`
2. 在 **stdout** 输出**唯一一行** readiness JSON：
   ```json
   {"protocol_version":"...","addr":"127.0.0.1:PORT","token":"<32字节hex>"}
   ```
3. 日志全部写 **stderr**
4. 宿主携带 `x-nyanyabot-token` 连接，依次 `Describe` → `AttachHost` → `Configure`
5. 宿主启动一个共享本机 `HostService`，为每个插件签发独立 host token（调用方身份由服务端绑定，插件不能伪造）

**不支持**远程 gRPC 插件。

## 作为路径依赖

当前工作区要求并列目录：

```text
parent/
  nyanyabot-proto/
  NyaNyaBot/
  AmiaBot/
```

```toml
[dependencies]
nyanyabot-proto = { path = "../nyanyabot-proto" }
```

## 开发插件（示意）

```rust
use std::sync::Arc;
use async_trait::async_trait;
use nyanyabot_proto::{Descriptor, Plugin, StructuredError, run_plugin};
use serde_json::Value;

struct MyPlugin;

#[async_trait]
impl Plugin for MyPlugin {
    async fn descriptor(&self) -> Result<Descriptor, StructuredError> {
        Ok(Descriptor {
            name: "My Plugin".into(),
            plugin_id: "external.my-plugin".into(),
            version: "0.1.0".into(),
            ..Default::default()
        })
    }
    async fn configure(&self, _config: Value) -> Result<(), StructuredError> { Ok(()) }
    async fn invoke(&self, _method: &str, _params: Value, _caller: &str)
        -> Result<Value, StructuredError>
    {
        Err(StructuredError::not_found("method is not exported"))
    }
    async fn handle(
        &self,
        _listener_id: &str,
        _event: Value,
        _match_data: Option<nyanyabot_proto::CommandMatch>,
        _trace_id: &str,
    ) -> Result<nyanyabot_proto::HandleResult, StructuredError> {
        Ok(nyanyabot_proto::HandleResult {})
    }
    async fn status(&self) -> Result<String, StructuredError> { Ok("OK".into()) }
    async fn shutdown(&self) -> Result<(), StructuredError> { Ok(()) }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    run_plugin(Arc::new(MyPlugin)).await
}
```

## 构建与测试

需要较新的 Rust 工具链（工作区使用 **edition 2024**）。

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## 相关仓库

- [NyaNyaBot](https://github.com/xiaocaoooo/NyaNyaBot) — 宿主、WebUI、内置插件
- [AmiaBot](https://github.com/xiaocaoooo/AmiaBot) — 外部插件集合

## 许可

MIT（见 workspace package 元数据）。
