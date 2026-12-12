# nyanyabot-proto

Shared gRPC protocol and Rust plugin runtime for **NyaNyaBot**.

This crate is the single source of truth for the contract between the NyaNyaBot host process
and its plugin processes. It lives in its own repository and is consumed as a **path dependency**
by the host and by every plugin crate, so both sides compile against identical generated stubs
and identical runtime helpers.

It provides:

- the `.proto` definition of the `nyanyabot.plugin.v1` package, in
  [`proto/nyanyabot/plugin/v1/plugin.proto`](proto/nyanyabot/plugin/v1/plugin.proto);
- tonic/prost generated clients and servers, built at compile time with a vendored `protoc`
  (no system `protoc` required) and exposed as `nyanyabot_proto::pb`;
- the plugin-side runtime: the `Plugin` trait, `run_plugin` / `run_plugin_with_host`, and the
  readiness handshake;
- the plugin-side view of the host: `HostClient`;
- shared plain-Rust types (`Descriptor`, `CommandMatch`, `HandleResult`, `StructuredError`,
  `Readiness`) and the shared authentication helpers for the `x-nyanyabot-token` metadata key.

The crate intentionally contains **no bot business logic** - no OneBot handling, no command
registry, no persistence. Everything here is protocol, transport bootstrap, and authentication.

Chinese version: [README_zh.md](README_zh.md).

## Contents at a glance

| Area | Provides | Source |
|------|----------|--------|
| Proto | `nyanyabot.plugin.v1` package, both services, all messages | `proto/nyanyabot/plugin/v1/plugin.proto` |
| Codegen | tonic server + client, `prost` messages, re-exported as `pb` | `build.rs`, `src/lib.rs` |
| `PluginService` | `Describe`, `Configure`, `Invoke`, `Handle`, `Status`, `AttachHost`, `Shutdown` | `src/plugin_runtime.rs` |
| `HostService` | `CallOneBot`, `CallDependency`, `GetStats`, `ReportCommandProgress` | `src/host_client.rs` |
| Plugin runtime | `Plugin` trait, `PluginServerState`, `run_plugin`, `run_plugin_with_host` | `src/plugin_runtime.rs` |
| Readiness | `Readiness`, `PROTOCOL_VERSION`, `generate_token`, `write_readiness` | `src/readiness.rs` |
| Auth | `TOKEN_METADATA_KEY`, `TokenInterceptor`, `extract_token`, `require_token` | `src/auth.rs` |
| Types | `Descriptor` + listener specs, `CommandMatch`, `HandleResult` | `src/types.rs` |
| Errors | `ErrorCode`, `StructuredError` and protobuf conversions | `src/error.rs` |

Relevant symbols are re-exported at the crate root (`src/lib.rs`); you can write
`use nyanyabot_proto::{Descriptor, Plugin, StructuredError, run_plugin_with_host}` without
touching module paths.

## Versioning and protocol compatibility

There are **two independent version numbers**. Do not confuse them:

| Version | Value / location | Purpose |
|---------|------------------|---------|
| Wire protocol version | `PROTOCOL_VERSION = "nyanyabot.plugin.v1"` (`src/readiness.rs`) | Runtime compatibility gate, exchanged in the readiness line |
| Crate version | `version = "0.1.0"` (`Cargo.toml`) | Cargo metadata only; not checked at runtime |

The compatibility rules enforced by the code:

1. A plugin prints `protocol_version` in its readiness JSON. The host validates it with
   `Readiness::validate` and then compares it against its own `PROTOCOL_VERSION` constant; any
   mismatch aborts the load with `protocol mismatch: got X want Y` (see `start_plugin_process`
   in the `nyanyabot` crate, `src/pluginhost/process.rs`).
2. The protocol package name is versioned in two places that must agree: the proto `package`
   statement (`nyanyabot.plugin.v1`), the file path (`proto/nyanyabot/plugin/v1/`), and
   `PROTOCOL_VERSION`.
3. `publish = false` (`Cargo.toml`), so this crate never reaches crates.io. Host and plugins are
   always built against the same git checkout, which turns most protocol skew into a compile
   error. The runtime check above exists for **prebuilt plugin binaries**, which is the only case
   where the two sides can genuinely disagree.
4. `Descriptor` and its sub-structures do not set `serde(deny_unknown_fields)` (`src/types.rs`),
   so a descriptor JSON produced by a newer plugin still parses on an older host; unknown keys are
   dropped. Fields the Rust types require (see [Key Rust types](#key-rust-types)) are the real
   compatibility surface.

Practical rules for changing the protocol:

- Adding an optional proto field or a new descriptor key is **compatible**: proto3 ignores unknown
  fields on the wire, and `#[serde(default)]` covers absent descriptor keys. Adding a new
  `ErrorCode` value is wire-compatible too, but a receiver that predates it degrades the value to
  `Internal` rather than rejecting the call.
- Renaming a field, changing a field's type or meaning, removing a field, or changing the
  `bytes`-as-JSON payload shape is **breaking**: introduce `proto/nyanyabot/plugin/v2/`, bump
  `PROTOCOL_VERSION`, and rebuild host and plugins from the same commit.
- The wire value `ERROR_CODE_UNSPECIFIED` (Rust: `pb::ErrorCode::Unspecified`) is not a business
  outcome: it converts to `ErrorCode::Internal` (`src/error.rs`), as does any numeric code the
  receiver does not know.

## Wire encoding

Most payload fields are `bytes` carrying **UTF-8 JSON**, so neither side needs a proto schema
change when a business payload grows. Control data stays strongly typed.

| Field | Encoding | Authoritative Rust type |
|-------|----------|-------------------------|
| `DescribeResponse.descriptor_json` | JSON object | `Descriptor` |
| `ConfigureRequest.config_json` | JSON object (non-object is rejected) | `serde_json::Value` |
| `InvokeRequest.params_json`, `InvokeResponse.result_json` | any JSON value | `serde_json::Value` |
| `HandleRequest.event_raw_json` | raw OneBot event JSON, or a synthesized cron event | `serde_json::Value` |
| `HandleResponse.result_json` | JSON object | `HandleResult` |
| `CallOneBotRequest.params_json`, `CallOneBotResponse.response_json` | any JSON value / OneBot API response JSON | `serde_json::Value` |
| `CommandMatch`, `StructuredError`, `GetStatsResponse`, all `*_id` / `*_addr` / `token` / `stage` fields | protobuf typed fields | generated `pb` types + `CommandMatch`, `StructuredError` |

Empty `bytes` is not the same as JSON `null`, and the runtime normalises it deliberately:

- `params_json` / `event_raw_json` empty → `Value::Null` (`parse_json_value`, `src/plugin_runtime.rs`).
- `config_json` empty **or** `null` → `{}`; any other non-object → `Status::invalid_argument`
  (`parse_json_object`, `src/plugin_runtime.rs`).
- Invalid JSON anywhere in these fields → `Status::invalid_argument` with the `serde_json` message.

## RPC reference

### PluginService (implemented by the plugin)

Served for you by `run_plugin` / `run_plugin_with_host`. Every handler checks the plugin token
before doing any work, so an unauthenticated call never reaches your `Plugin` implementation.

| RPC | Request → Response | Purpose |
|-----|--------------------|---------|
| `Describe` | `DescribeRequest` → `DescribeResponse` | Return the plugin manifest as JSON |
| `Configure` | `ConfigureRequest` → `ConfigureResponse` | Push the effective plugin configuration |
| `Invoke` | `InvokeRequest` → `InvokeResponse` | Call an exported method (plugin-to-plugin API) |
| `Handle` | `HandleRequest` → `HandleResponse` | Deliver an event, matched command, or cron fire |
| `Status` | `StatusRequest` → `StatusResponse` | Free-form health string |
| `AttachHost` | `AttachHostRequest` → `AttachHostResponse` | Hand the plugin the host address + host token |
| `Shutdown` | `ShutdownRequest` → `ShutdownResponse` | Ask the plugin to release resources |

Field-level semantics, as implemented in `src/plugin_runtime.rs`:

- **`Describe`** - calls `Plugin::descriptor`, normalises it with `ensure_descriptor_arrays`,
  caches `descriptor.plugin_id` for later `Invoke` logging, and serialises it into
  `descriptor_json`. The host rejects a plugin whose `plugin_id` is empty or blank.
- **`Configure`** - `config_json` must decode to a JSON object; the object is passed to
  `Plugin::configure` unchanged (no schema validation happens in this crate; the host substitutes
  global template values before sending).
- **`Invoke`** - `method` names an entry of `Descriptor.exports`. `caller_plugin_id` is
  **filled in by the host**; `src/plugin_runtime.rs` passes it through verbatim, and a plugin must
  treat any self-supplied value as untrusted (see the comment on `InvokeRequest.caller_plugin_id`
  in the proto). Business failures travel **in-band**: `InvokeResponse.error` is set and
  `result_json` is empty. The RPC itself returns gRPC `OK`.
- **`Handle`** - `listener_id` is the `id` of the declared `CommandListener` / `EventListener` /
  `CronListener`. `match` is present for command dispatches and absent (`None`) for events and
  cron fires. `trace_id` is the host's per-invocation correlation id; echo it back through
  `ReportCommandProgress` to attribute work to a command. The response `result_json` is the
  serialised `HandleResult`.
- **`Status`** - the string is surfaced by the host as-is; `Plugin::status` is where a plugin
  reports anything a human must read.
- **`AttachHost`** - `host_addr` is the host's `127.0.0.1:port` `HostService` endpoint, `token` is
  the host token for this plugin, `plugin_id` is the identity the host bound that token to. The
  runtime opens a `HostClient` immediately, stores it in the shared slot, and maps a connection
  failure to `Status::unavailable`. A non-empty `plugin_id` overwrites the cached descriptor id.
- **`Shutdown`** - calls `Plugin::shutdown` and returns. It does **not** terminate the process:
  `run_plugin_with_host` keeps serving. The host kills the child process after this call returns,
  so treat `shutdown` as "flush and release", and do not block it on a long join.

### HostService (implemented by the host)

In practice a plugin reaches it through `HostClient`, which attaches the host token automatically;
hand-rolling a `HostServiceClient` means you must attach that token yourself. The host
implementation lives in the `nyanyabot` crate (`src/pluginhost/host_service.rs`).

| RPC | Request → Response | Purpose |
|-----|--------------------|---------|
| `CallOneBot` | `CallOneBotRequest` → `CallOneBotResponse` | Execute a OneBot 11 action through the host's connection |
| `CallDependency` | `CallDependencyRequest` → `CallDependencyResponse` | Call another plugin's exported method |
| `GetStats` | `GetStatsRequest` → `GetStatsResponse` | Read host-global traffic counters |
| `ReportCommandProgress` | `ReportCommandProgressRequest` → `ReportCommandProgressResponse` | Tell the host a command became effective |

- **`CallOneBot`** - `action` is the OneBot action name, `params_json` its parameters, `self_id`
  selects the account (0 when the plugin does not care), `trace_id` correlates with the triggering
  `Handle`. The response is the raw OneBot API JSON. When `trace_id` is non-empty the host counts
  the call as plugin-attributed traffic; an empty `trace_id` deliberately skips that accounting.
- **`CallDependency`** - `target_plugin_id` + `method` + `params_json`. The host resolves the
  caller from the token, then gates the call: caller enabled, target enabled, the dependency
  declared in the caller's `Descriptor.dependencies`, and the method present in the target's
  `exports`. Each rejection is returned **in-band** as a `StructuredError`, so a plugin sees a
  normal `Err(StructuredError)` rather than a transport error. Empty `result_json` decodes to
  `Value::Null`.
- **`GetStats`** - `recv_count` / `sent_count` are host-global counters, `start_time` is RFC3339,
  and `uptime` is a **display string** rendered by the host (for example `1分34秒`), not a
  machine-readable duration. Recompute from `start_time` if you need numbers. Per-plugin counters
  are not part of this RPC.
- **`ReportCommandProgress`** - `stage` is trimmed and lower-cased by the host and must be
  `"effective"`; anything else is `Status::invalid_argument`. An empty `trace_id` is rejected the
  same way. `HostClient::report_command_effective` is the wrapper that sends this stage. Progress
  is attributed to the token-bound caller identity, so a plugin cannot claim another plugin's
  command. Use it to drive host-side reactions (for example an emoji acknowledgement) without
  sending a message.

## Key Rust types

All of these are plain serde structs; the JSON they produce is what crosses the wire.

### `Descriptor` (`src/types.rs`)

| Field | Required in JSON | Notes |
|-------|------------------|-------|
| `name`, `plugin_id`, `version`, `author`, `description` | yes | No `serde(default)`; omitting one makes the descriptor fail to parse on the host. `plugin_id` must be non-blank. |
| `dependencies` | no (`#[serde(default)]`) | Plugin ids this plugin may call via `CallDependency`; undeclared targets are refused. |
| `exports` | no | `ExportSpec { name, description, params_schema, result_schema }` - the `Invoke` surface. Schemas are JSON Schema objects, defaulting to `{}`. |
| `config` | no (`Option`) | `ConfigSpec { version, description, schema, default }` - drives the host WebUI config editor. |
| `commands` | no | `CommandListener { name, id, description, pattern, match_raw, handler }` |
| `events` | no | `EventListener { name, id, description, event, handler }` |
| `crons` | no | `CronListener { name, id, description, schedule, handler }` |

- `pattern` is compiled as a regular expression by the host **after** the configured command
  prefix has been stripped. Set `match_raw: true` to match the raw message text instead of the
  extracted plain-text content.
- `schedule` is a cron expression string parsed by the host with the `cron` crate
  (`Schedule::from_str`); the bundled example plugin uses the 6-field form `0 * * * * *`.
- `handler` names the branch your `Plugin::handle` uses for that listener; `listener_id` in
  `HandleRequest` is the listener's `id`.
- `ensure_descriptor_arrays(&mut descriptor)` normalises the structure the WebUI depends on: it
  forces `params_schema` / `result_schema` to objects and fills `config.schema` / `config.default`
  with `{}` when absent. `Descriptor::to_json_bytes` and `Descriptor::from_json_bytes` both apply
  it, and the `Describe` handler applies it again, so hand-built descriptors cannot leak `null`
  schema fields.

### `CommandMatch` (`src/types.rs`)

| Field | Meaning |
|-------|---------|
| `full` | The whole regex match (capture group 0). |
| `groups` | Positional capture groups starting at index 1; a group that did not participate is present as an empty string. |

Produced by the host, not by the plugin. Named groups are also captured by the host's regex, but
only positional groups are exposed on the wire, so read named values positionally.

### `HandleResult` (`src/types.rs`)

Single field `handled: bool`, defaulting to `false`. The constructor helpers are
`HandleResult::handled()` and `HandleResult::ignored()`.

Return `handled: true` only when the invocation actually did something. Soft filters, cooldowns,
and "this was not mine after all" paths must return `false`, because the host feeds the flag into
command-reaction finalisation and trace accounting. Returning `true` for a no-op makes the host
react to a command that did nothing.

### `Readiness` (`src/readiness.rs`)

The handshake record - see [Readiness protocol](#readiness-protocol-and-the-stdout-constraint).

### `Plugin` (`src/plugin_runtime.rs`)

One method per `PluginService` RPC, with the JSON already decoded:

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

The trait is `Send + Sync + 'static` and object-safe (`Arc<dyn Plugin>` is what the runtime
stores). `PluginServerState` is the `PluginService` implementation wrapping your `Arc<dyn Plugin>`
plus its token, the host slot, and the cached `plugin_id`.

## Authentication

One metadata key, **two independent tokens per plugin process**. The direction matters:

| Token | Generated by | Travels in | Injected by | Verified by |
|-------|--------------|------------|-------------|-------------|
| **plugin token** | the plugin, in `run_plugin_with_host` (`src/plugin_runtime.rs`), via `generate_token` | the readiness line on stdout | the host, using `TokenInterceptor` on its `PluginServiceClient` | `require_token` at the top of every `PluginService` handler |
| **host token** | the host, one per plugin instance | `AttachHostRequest.token` | `HostClient`, using `TokenInterceptor` | the host's `HostService`, which maps the token back to a `plugin_id` |

- The key name is `TOKEN_METADATA_KEY = "x-nyanyabot-token"` (`src/auth.rs`).
- `require_token` (`src/auth.rs`) distinguishes the two failure modes: `unauthenticated` with
  `"missing plugin token"` when the metadata is absent, `"invalid plugin token"` when it does not
  match. `tests/handshake.rs` asserts that an unauthenticated `Describe` fails with
  `tonic::Code::Unauthenticated` before any plugin code runs.
- `TokenInterceptor` fails a call with `Status::internal("invalid auth token metadata")` if the
  token is not representable as ASCII metadata. Tokens from `generate_token` are lowercase hex and
  always valid - do not substitute your own secret here without checking that.
- **Caller identity is not self-declared.** The host keeps a `token -> plugin_id` map populated
  when the plugin is loaded, and derives the caller from it on every `HostService` request. A
  plugin cannot impersonate another plugin, and `Invoke`'s `caller_plugin_id` is filled in by the
  host from that binding, never from plugin-supplied data.
- Tokens are per process and per instance: the host mints a fresh host token for each plugin id it
  loads and unbinds it when the plugin stops. Nothing is persisted across restarts.
- **Loopback only.** Plugins bind `127.0.0.1:0` and the host serves `HostService` on
  `127.0.0.1:0`; there is no TLS and no remote plugin support. A local process that can reach the
  port is inside your trust boundary.

## Readiness protocol and the stdout constraint

`run_plugin_with_host` performs this sequence, in this order (`src/plugin_runtime.rs`):

1. generate a 32-byte token, hex encoded to 64 characters (`generate_token`);
2. bind a TCP listener on `127.0.0.1:0` and read back the assigned port;
3. write **exactly one** readiness line to stdout and flush it (`write_readiness`);
4. log `plugin listening on ... protocol=...` to **stderr**;
5. serve `PluginService` on that listener until the process dies.

The line is a single compact JSON object with no surrounding text:

```json
{"protocol_version":"nyanyabot.plugin.v1","addr":"127.0.0.1:41237","token":"<64 hex chars>"}
```

| Field | Validation performed by `Readiness::validate` |
|-------|-----------------------------------------------|
| `protocol_version` | must equal `PROTOCOL_VERSION` exactly |
| `addr` | must be non-blank; `127.0.0.1:port` in practice |
| `token` | must be exactly 64 ASCII hex characters (32 bytes) |

### stdout is a control channel, not a log sink

**The host reads exactly one line from the plugin's stdout - the first one - and parses it as
readiness.** Every other byte on stdout corrupts the handshake, and the failure looks like
`plugin closed stdout before readiness` or a serde parse error, with a plugin process that is
perfectly healthy apart from being unreadable.

Therefore:

- Anything that writes to stdout is forbidden: `println!`, `print!`,
  `write!(std::io::stdout(), ..)`, and third-party loggers that default to stdout. Anything that
  writes to stderr is correct: `eprintln!`, `eprint!`, `writeln!(std::io::stderr(), ..)`. (`dbg!`
  writes to stderr, so it will not corrupt the handshake - but do not ship it.)
- A `tracing_subscriber` set up with its **default writer logs to stdout** and will break the
  handshake. Pin it to stderr, which is what the shipped plugins do:

  ```rust
  tracing_subscriber::fmt()
      .with_env_filter(
          EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
      )
      .with_writer(std::io::stderr)
      .init();
  ```

- A panic message goes to stderr, which is safe, but it usually means the listener was never bound
  and the host hits its deadline instead.
- Do not buffer the readiness line. `write_readiness` locks stdout, writes, and flushes; call it
  (or `run_plugin*`) before doing slow work, since the host only waits `10s` for it.
- Do not print a banner, a version string, or a startup timing to stdout. The host forwards
  stderr lines to its own stderr prefixed with `[plugin] `, so stderr is both visible and correct.
- If you need to write the handshake yourself, use `Readiness::to_json_line` plus
  `write_readiness`, or construct the value with `Readiness::new(addr, token)`, which sets
  `protocol_version` for you. Never hand-write the JSON.

## Plugin-side integration

Add the crate as a path dependency (see [below](#using-as-a-path-dependency)), implement
`Plugin`, and call one of the two entry points:

| Entry point | Use when |
|-------------|----------|
| `run_plugin(plugin)` | the plugin never calls back into the host |
| `run_plugin_with_host(plugin, host)` | the plugin needs `HostClient` - share the `Arc<RwLock<Option<HostClient>>>` slot with your struct |

`run_plugin` is exactly `run_plugin_with_host` with a private, unreachable slot, so a plugin that
might later need the host should start with the second form.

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
        // Clone the client out of the slot: HostClient methods take &mut self,
        // and holding the read guard across an await is unnecessary.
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
    // Logging MUST go to stderr: stdout carries the readiness line.
    let host = Arc::new(RwLock::new(None));
    let plugin = Arc::new(MyPlugin { host: host.clone() });
    run_plugin_with_host(plugin, host).await
}
```

Notes that matter in practice:

- Until `AttachHost` has succeeded, the slot is `None`. `Handle` normally arrives after attach,
  but a plugin that spawns background tasks at `configure` time must handle the empty slot.
- Every `HostClient` method takes `&mut self`; the handle is `Clone`, so clone it out of the lock
  (as above) instead of holding a write guard across network awaits.
- Ignore `HostClient` errors in user-visible paths only when you have a fallback: transport
  failures are reported as `ErrorCode::Internal`, which is indistinguishable from a genuine host
  fault (see [Error model](#error-model)).
- The host may start one executable for several configured plugin ids and overwrites the
  descriptor's `plugin_id` with the id it asked for. Do not assume "one process, one plugin" from
  inside the plugin; read the identity from `AttachHost.plugin_id`.
- `PluginService` requests are served concurrently - do not rely on ordering between `Handle`
  calls. The host re-pushes `Configure` whenever plugin or global config is saved (its Web handlers
  call `reconfigure_plugin` / `reconfigure_all`), so `configure` must be idempotent.

## Host-side integration

This crate does **not** provide a host implementation; the host lives in the `nyanyabot` crate.
What this crate gives a host is the generated `HostServiceServer` / `PluginServiceClient` pair,
the shared types, and the auth primitives. A host must:

1. bind one shared `HostService` on `127.0.0.1:0` for all plugins;
2. spawn the plugin executable with stdout and stderr piped;
3. read the first stdout line, `Readiness::parse_line`, `validate`, and compare `protocol_version`;
4. connect `PluginServiceClient::with_interceptor(channel, TokenInterceptor::new(&readiness.token))`;
5. call `Describe`, then `AttachHost { host_addr, token, plugin_id }`, then `Configure`;
6. on stop, call `Shutdown`, then kill the child process;
7. derive the caller identity for every `HostService` request from the token, never from a
   request field.

For hosts and host-side tests, the useful pieces are:

| Item | Role |
|------|------|
| `PluginServiceClient` + `TokenInterceptor` | drive a plugin process |
| `HostServiceServer` | serve the callback API |
| `Descriptor::from_json_bytes` | decode `Describe` output with normalisation applied |
| `ensure_descriptor_arrays` | normalise a descriptor you built by hand |
| `generate_token` | mint host tokens (32 random bytes, lowercase hex) |
| `extract_token` | read `x-nyanyabot-token` in a `HostService` handler |
| `PROTOCOL_VERSION` | the value to compare against |
| `StructuredError::to_pb` / `from_pb` | move business errors through `*_error` fields |

`plugin_runtime::serve_plugin_for_test` (module path, not re-exported at the crate root) starts a
`PluginService` in-process on `127.0.0.1:0` and returns `(addr, token, JoinHandle)`. It skips the
readiness line entirely, so host tests can exercise the RPC surface without spawning a child
process - which is also why it is not part of the public re-exports.

## Error model

`StructuredError { code: ErrorCode, message: String }` (`src/error.rs`) is the business error type.
`Display` renders `CODE: message` (for example `NOT_FOUND: no method ping`) and the constructor
trims the message. Codes are `FORBIDDEN`, `NOT_FOUND`, `INVALID_PARAMS`, `INTERNAL`
(`ErrorCode::as_str`), with `from_str_loose` mapping any unknown or malformed string to
`Internal`.

Business errors reach the caller through **two different channels**, and the difference is visible
in the generated clients:

| `ErrorCode` | gRPC `Status` (out-of-band channel) | In-band channel |
|-------------|-------------------------------------|------------------|
| `Forbidden` | `PermissionDenied` | `InvokeResponse.error`, `CallDependencyResponse.error` |
| `NotFound` | `NotFound` | same |
| `InvalidParams` | `InvalidArgument` | same |
| `Internal` | `Internal` | same |

- `Describe`, `Configure`, `Handle`, `Status`, `Shutdown` use `status_from_structured`
  (`src/plugin_runtime.rs`): the business code becomes a gRPC status and the response body is
  empty.
- `Invoke` and `CallDependency` return gRPC `OK` with `error` set, because their payload is a
  value, not a success flag. `HostClient::call_dependency` and the host's `Invoke` client check
  the `error` field first and turn it back into `Err(StructuredError)`.
- Everything else is transport-level and **lossy**: `HostClient` converts a failed gRPC call into
  `StructuredError::internal(status.to_string())`, and the host does the same for its
  `PluginService` calls. A plugin that sees `INTERNAL` with a message containing `status:
  Unauthenticated` or `transport error` is looking at an auth or connectivity problem, not a
  business rejection. Match on message content only for diagnostics; never branch on it.
- Malformed JSON from the peer is a transport-level `Status::invalid_argument`, not a
  `StructuredError`, and `AttachHost` connect failures are `Status::unavailable`.
- `pb::ErrorCode::Unspecified` never survives conversion: it becomes `Internal`
  (`impl From<pb::ErrorCode> for ErrorCode`), as do unknown numeric codes (`StructuredError::from_pb`).

## Building and code generation

Generation happens in `build.rs`: `prost-build` + `tonic-build` compile
`proto/nyanyabot/plugin/v1/plugin.proto` with `protoc-bin-vendored`, and `src/lib.rs` pulls the
result in with `tonic::include_proto!("nyanyabot.plugin.v1")` as `nyanyabot_proto::pb`. Nothing is
generated into the source tree, so there is nothing to re-run by hand and no drift to commit. Both
server and client stubs are generated (`.build_server(true).build_client(true)`), which is why one
crate serves both sides.

Requires a recent Rust toolchain: the crate uses `edition = "2024"`.

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

The suite is small by design - the handshake, the auth guard, and the JSON/error conversions are
the parts that break silently: five unit tests (`src/auth.rs`, `src/error.rs`, `src/readiness.rs`)
and one integration test (`tests/handshake.rs`, which asserts that `Describe` is `Unauthenticated`
without a token and works with one).

This repository has no `[workspace]` table and no parent workspace, so it is its own Cargo
workspace root and `--workspace` is equivalent to the defaults. `Cargo.lock` is committed; pass
`--locked` if you want the build to fail rather than rewrite it.

## Using as a path dependency

The crate is not published (`publish = false`), and the current workspaces reference it by a
sibling path:

```text
parent/
  nyanyabot-proto/
  NyaNyaBot/
  <plugin crate or workspace>/
```

```toml
[dependencies]
nyanyabot-proto = { path = "../nyanyabot-proto" }
```

From a Cargo workspace, declare it once in `[workspace.dependencies]` and inherit it in each
member with `nyanyabot-proto = { workspace = true }`, which is what the `nyanyabot` workspace does
for its host and built-in plugin crates.

A plugin additionally needs `async-trait`, `serde_json`, and a `tokio` runtime with the `rt` and
`macros` features; this crate re-exports nothing from those, so declare them directly.

## Related repositories

- [NyaNyaBot](https://github.com/xiaocaoooo/NyaNyaBot) - the host process: WebUI, plugin manager,
  `HostService` implementation, dispatcher, and the built-in plugin crates
  (`nyanyabot-plugin-echo`, `-cron`, `-configdump`, `-builtin-status`), which are the reference
  examples for everything described here.
- [NyaNyaBotConnect](https://github.com/xiaocaoooo/NyaNyaBotConnect) - the client-side protocol
  bridge: it connects to the host over its own encrypted protocol and exposes OneBot / Milky /
  Satori endpoints downstream. It is a sibling component of the same system and deliberately does
  **not** depend on this crate - nothing in it speaks `nyanyabot.plugin.v1`.

## License

MIT, per the `license` field in `Cargo.toml`. The crate is internal tooling: `publish = false`
means it is consumed from source, and the license field records intent rather than a crates.io
release.
