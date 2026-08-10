use std::sync::Arc;

use async_trait::async_trait;
use nyanyabot_proto::pb::plugin_service_client::PluginServiceClient;
use nyanyabot_proto::pb::{DescribeRequest, StatusRequest};
use nyanyabot_proto::{
    CommandMatch, Descriptor, HandleResult, HostClient, PROTOCOL_VERSION, Plugin,
    PluginServerState, StructuredError, TokenInterceptor, ensure_descriptor_arrays,
};
use serde_json::Value;
use tonic::Request;
use tonic::transport::Server;

struct DummyPlugin;

#[async_trait]
impl Plugin for DummyPlugin {
    async fn descriptor(&self) -> Result<Descriptor, StructuredError> {
        Ok(Descriptor {
            name: "Dummy".into(),
            plugin_id: "test.dummy".into(),
            version: "0.1.0".into(),
            author: "test".into(),
            description: "dummy".into(),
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
        _caller_plugin_id: &str,
    ) -> Result<Value, StructuredError> {
        Err(StructuredError::not_found(format!("no method {method}")))
    }

    async fn handle(
        &self,
        _listener_id: &str,
        _event_raw: Value,
        _match_data: Option<CommandMatch>,
        _trace_id: &str,
    ) -> Result<HandleResult, StructuredError> {
        Ok(HandleResult::default())
    }

    async fn status(&self) -> Result<String, StructuredError> {
        Ok("OK".into())
    }

    async fn shutdown(&self) -> Result<(), StructuredError> {
        Ok(())
    }
}

#[tokio::test]
async fn describe_requires_token_and_works() {
    let token = nyanyabot_proto::generate_token();
    let state = PluginServerState::new(Arc::new(DummyPlugin), token.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let incoming = tokio_stream::wrappers::TcpListenerStream::new(listener);
    tokio::spawn(async move {
        Server::builder()
            .add_service(nyanyabot_proto::PluginServiceServer::new(state))
            .serve_with_incoming(incoming)
            .await
            .unwrap();
    });

    // Missing token should fail.
    let mut raw = PluginServiceClient::connect(format!("http://{addr}"))
        .await
        .unwrap();
    let err = raw
        .describe(Request::new(DescribeRequest {}))
        .await
        .unwrap_err();
    assert_eq!(err.code(), tonic::Code::Unauthenticated);

    let channel = tonic::transport::Channel::from_shared(format!("http://{addr}"))
        .unwrap()
        .connect()
        .await
        .unwrap();
    let mut client = PluginServiceClient::with_interceptor(channel, TokenInterceptor::new(token));
    let resp = client
        .describe(Request::new(DescribeRequest {}))
        .await
        .unwrap()
        .into_inner();
    let mut desc = Descriptor::from_json_bytes(&resp.descriptor_json).unwrap();
    ensure_descriptor_arrays(&mut desc);
    assert_eq!(desc.plugin_id, "test.dummy");

    let status = client
        .status(Request::new(StatusRequest {}))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(status.status, "OK");
    assert_eq!(PROTOCOL_VERSION, "nyanyabot.plugin.v1");
    let _ = HostClient::connect; // type smoke
}
