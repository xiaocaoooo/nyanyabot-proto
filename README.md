# nyanyabot-proto

Shared gRPC protocol and Rust plugin runtime for **NyaNyaBot**.

This crate defines `nyanyabot.plugin.v1`, generates tonic/prost stubs (vendored `protoc`), and provides the host/plugin helpers used by both the host and external plugin processes.

It intentionally contains **no AmiaBot business logic**.

## Contents

| Area | Description |
|------|-------------|
| Proto | `proto/nyanyabot/plugin/v1/plugin.proto` |
| `PluginService` | `Describe`, `Configure`, `Invoke`, `Handle`, `Status`, `AttachHost`, `Shutdown` |
| `HostService` | `CallOneBot`, `CallDependency`, `GetStats` |
| Runtime | `Plugin` trait, `HostClient`, `run_plugin` / `run_plugin_with_host` |
| Auth | Readiness JSON on stdout, `x-nyanyabot-token` metadata |
| Errors | Structured business codes: `FORBIDDEN`, `NOT_FOUND`, `INVALID_PARAMS`, `INTERNAL` |

Opaque business payloads (descriptor, config, OneBot params, events, invoke args/results) travel as UTF-8 JSON `bytes`. Command match, protocol version, stats, and structured errors use typed protobuf fields.

## Local plugin model

1. Plugin binds `127.0.0.1:0`
2. Prints **one** readiness JSON line on **stdout**:
   ```json
   {"protocol_version":"...","addr":"127.0.0.1:PORT","token":"<32-byte hex>"}
   ```
3. All logs go to **stderr**
4. Host connects with `x-nyanyabot-token`, then `Describe` → `AttachHost` → `Configure`
5. Host runs one shared local `HostService`; each plugin gets its own host token (caller identity is bound server-side)

Remote gRPC plugins are **not** supported.

## Use as a path dependency

Sibling layout (required by current workspaces):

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

## Develop a plugin (sketch)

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

## Build & test

Requires a recent Rust toolchain (workspace uses **edition 2024**).

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Related repos

- [NyaNyaBot](https://github.com/xiaocaoooo/NyaNyaBot) — host process, WebUI, built-in plugins
- [AmiaBot](https://github.com/xiaocaoooo/AmiaBot) — external plugin suite

## License

MIT (see workspace package metadata).
