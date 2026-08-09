#![allow(clippy::result_large_err)]
use std::net::SocketAddr;
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;
use tokio::sync::RwLock;
use tonic::transport::Server;
use tonic::{Request, Response, Status};
use tracing::info;

use crate::auth::require_token;
use crate::error::{ErrorCode, StructuredError};
use crate::host_client::HostClient;
use crate::pb::plugin_service_server::{PluginService, PluginServiceServer};
use crate::pb::{
    AttachHostRequest, AttachHostResponse, ConfigureRequest, ConfigureResponse, DescribeRequest,
    DescribeResponse, HandleRequest, HandleResponse, InvokeRequest, InvokeResponse,
    ShutdownRequest, ShutdownResponse, StatusRequest, StatusResponse,
};
use crate::readiness::{Readiness, generate_token, write_readiness};
use crate::types::{CommandMatch, Descriptor, HandleResult};

/// Async plugin trait implemented by every plugin binary.
#[async_trait]
pub trait Plugin: Send + Sync + 'static {
    async fn descriptor(&self) -> Result<Descriptor, StructuredError>;
    async fn configure(&self, config: Value) -> Result<(), StructuredError>;
    async fn invoke(
        &self,
        method: &str,
        params: Value,
        caller_plugin_id: &str,
    ) -> Result<Value, StructuredError>;
    async fn handle(
        &self,
        listener_id: &str,
        event_raw: Value,
        match_data: Option<CommandMatch>,
        trace_id: &str,
    ) -> Result<HandleResult, StructuredError>;
    async fn status(&self) -> Result<String, StructuredError>;
    async fn shutdown(&self) -> Result<(), StructuredError>;
}

#[derive(Clone)]
pub struct PluginServerState {
    plugin: Arc<dyn Plugin>,
    token: String,
    host: Arc<RwLock<Option<HostClient>>>,
    plugin_id: Arc<RwLock<String>>,
}

impl PluginServerState {
    pub fn new(plugin: Arc<dyn Plugin>, token: String) -> Self {
        Self::new_with_host(plugin, token, Arc::new(RwLock::new(None)))
    }

    pub fn new_with_host(
        plugin: Arc<dyn Plugin>,
        token: String,
        host: Arc<RwLock<Option<HostClient>>>,
    ) -> Self {
        Self {
            plugin,
            token,
            host,
            plugin_id: Arc::new(RwLock::new(String::new())),
        }
    }

    pub fn host_handle(&self) -> Arc<RwLock<Option<HostClient>>> {
        self.host.clone()
    }

    pub fn token(&self) -> &str {
        &self.token
    }
}

#[async_trait]
impl PluginService for PluginServerState {
    async fn describe(
        &self,
        request: Request<DescribeRequest>,
    ) -> Result<Response<DescribeResponse>, Status> {
        require_token(&request, &self.token)?;
        let mut desc = self
            .plugin
            .descriptor()
            .await
            .map_err(status_from_structured)?;
        crate::types::ensure_descriptor_arrays(&mut desc);
        {
            let mut pid = self.plugin_id.write().await;
            *pid = desc.plugin_id.clone();
        }
        let descriptor_json = desc
            .to_json_bytes()
            .map_err(|e| Status::internal(e.to_string()))?;
        Ok(Response::new(DescribeResponse { descriptor_json }))
    }

    async fn configure(
        &self,
        request: Request<ConfigureRequest>,
    ) -> Result<Response<ConfigureResponse>, Status> {
        require_token(&request, &self.token)?;
        let cfg = parse_json_object(&request.into_inner().config_json)?;
        self.plugin
            .configure(cfg)
            .await
            .map_err(status_from_structured)?;
        Ok(Response::new(ConfigureResponse {}))
    }

    async fn invoke(
        &self,
        request: Request<InvokeRequest>,
    ) -> Result<Response<InvokeResponse>, Status> {
        require_token(&request, &self.token)?;
        let args = request.into_inner();
        let params = if args.params_json.is_empty() {
            Value::Null
        } else {
            parse_json_value(&args.params_json)?
        };
        match self
            .plugin
            .invoke(&args.method, params, &args.caller_plugin_id)
            .await
        {
            Ok(result) => {
                let result_json =
                    serde_json::to_vec(&result).map_err(|e| Status::internal(e.to_string()))?;
                Ok(Response::new(InvokeResponse {
                    result_json,
                    error: None,
                }))
            }
            Err(err) => Ok(Response::new(InvokeResponse {
                result_json: Vec::new(),
                error: Some(err.to_pb()),
            })),
        }
    }

    async fn handle(
        &self,
        request: Request<HandleRequest>,
    ) -> Result<Response<HandleResponse>, Status> {
        require_token(&request, &self.token)?;
        let args = request.into_inner();
        let event = parse_json_value(&args.event_raw_json)?;
        let match_data = args.r#match.map(|m| CommandMatch {
            full: m.full,
            groups: m.groups,
        });
        let result = self
            .plugin
            .handle(&args.listener_id, event, match_data, &args.trace_id)
            .await
            .map_err(status_from_structured)?;
        let result_json =
            serde_json::to_vec(&result).map_err(|e| Status::internal(e.to_string()))?;
        Ok(Response::new(HandleResponse { result_json }))
    }

    async fn status(
        &self,
        request: Request<StatusRequest>,
    ) -> Result<Response<StatusResponse>, Status> {
        require_token(&request, &self.token)?;
        let status = self.plugin.status().await.map_err(status_from_structured)?;
        Ok(Response::new(StatusResponse { status }))
    }

    async fn attach_host(
        &self,
        request: Request<AttachHostRequest>,
    ) -> Result<Response<AttachHostResponse>, Status> {
        require_token(&request, &self.token)?;
        let args = request.into_inner();
        if !args.plugin_id.is_empty() {
            let mut pid = self.plugin_id.write().await;
            *pid = args.plugin_id;
        }
        let client = HostClient::connect(&args.host_addr, &args.token)
            .await
            .map_err(|e| Status::unavailable(format!("attach host failed: {e}")))?;
        {
            let mut host = self.host.write().await;
            *host = Some(client);
        }
        Ok(Response::new(AttachHostResponse {}))
    }

    async fn shutdown(
        &self,
        request: Request<ShutdownRequest>,
    ) -> Result<Response<ShutdownResponse>, Status> {
        require_token(&request, &self.token)?;
        self.plugin
            .shutdown()
            .await
            .map_err(status_from_structured)?;
        Ok(Response::new(ShutdownResponse {}))
    }
}

fn parse_json_value(bytes: &[u8]) -> Result<Value, Status> {
    if bytes.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_slice(bytes).map_err(|e| Status::invalid_argument(e.to_string()))
}

fn parse_json_object(bytes: &[u8]) -> Result<Value, Status> {
    if bytes.is_empty() {
        return Ok(Value::Object(Default::default()));
    }
    let v = parse_json_value(bytes)?;
    if v.is_null() {
        return Ok(Value::Object(Default::default()));
    }
    if !v.is_object() {
        return Err(Status::invalid_argument(
            "config_json must be a JSON object",
        ));
    }
    Ok(v)
}

fn status_from_structured(err: StructuredError) -> Status {
    match err.code {
        ErrorCode::Forbidden => Status::permission_denied(err.message),
        ErrorCode::NotFound => Status::not_found(err.message),
        ErrorCode::InvalidParams => Status::invalid_argument(err.message),
        ErrorCode::Internal => Status::internal(err.message),
    }
}

/// Bootstrap a plugin process:
/// 1. listen on 127.0.0.1:0
/// 2. print readiness JSON on stdout
/// 3. serve PluginService until shutdown
pub async fn run_plugin(
    plugin: Arc<dyn Plugin>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    run_plugin_with_host(plugin, Arc::new(RwLock::new(None))).await
}

/// Run a plugin and share the host client slot with the plugin implementation.
pub async fn run_plugin_with_host(
    plugin: Arc<dyn Plugin>,
    host: Arc<RwLock<Option<HostClient>>>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let token = generate_token();
    let state = PluginServerState::new_with_host(plugin, token.clone(), host);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let readiness = Readiness::new(addr.to_string(), token);
    write_readiness(&readiness)?;
    eprintln!(
        "plugin listening on {} protocol={}",
        readiness.addr, readiness.protocol_version
    );

    let incoming = tokio_stream::wrappers::TcpListenerStream::new(listener);
    Server::builder()
        .add_service(PluginServiceServer::new(state))
        .serve_with_incoming(incoming)
        .await?;
    info!("plugin server stopped");
    Ok(())
}

/// Helper used by host-side unit tests to serve a plugin in-process.
pub async fn serve_plugin_for_test(
    plugin: Arc<dyn Plugin>,
) -> Result<
    (
        SocketAddr,
        String,
        tokio::task::JoinHandle<Result<(), tonic::transport::Error>>,
    ),
    Box<dyn std::error::Error + Send + Sync>,
> {
    let token = generate_token();
    let state = PluginServerState::new(plugin, token.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let incoming = tokio_stream::wrappers::TcpListenerStream::new(listener);
    let handle = tokio::spawn(async move {
        Server::builder()
            .add_service(PluginServiceServer::new(state))
            .serve_with_incoming(incoming)
            .await
    });
    Ok((addr, token, handle))
}
