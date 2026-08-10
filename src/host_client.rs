use serde_json::Value;
use tonic::Request;
use tonic::transport::Channel;

use crate::auth::TokenInterceptor;
use crate::error::{ErrorCode, StructuredError};
use crate::pb::host_service_client::HostServiceClient;
use crate::pb::{
    CallDependencyRequest, CallOneBotRequest, GetStatsRequest, GetStatsResponse,
    ReportCommandProgressRequest,
};

type AuthedHostClient =
    HostServiceClient<tonic::service::interceptor::InterceptedService<Channel, TokenInterceptor>>;

#[derive(Clone, Debug)]
pub struct HostClient {
    inner: AuthedHostClient,
}

impl HostClient {
    pub async fn connect(
        addr: &str,
        token: &str,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let endpoint = if addr.starts_with("http://") || addr.starts_with("https://") {
            addr.to_string()
        } else {
            format!("http://{addr}")
        };
        let channel = Channel::from_shared(endpoint)?.connect().await?;
        let inner = HostServiceClient::with_interceptor(channel, TokenInterceptor::new(token));
        Ok(Self { inner })
    }

    pub async fn call_onebot(
        &mut self,
        action: &str,
        params: &Value,
        self_id: i64,
        trace_id: &str,
    ) -> Result<Value, StructuredError> {
        let params_json = serde_json::to_vec(params)
            .map_err(|e| StructuredError::invalid_params(e.to_string()))?;
        let req = CallOneBotRequest {
            action: action.to_string(),
            params_json,
            trace_id: trace_id.to_string(),
            self_id,
        };
        let resp = self
            .inner
            .call_one_bot(Request::new(req))
            .await
            .map_err(|s| StructuredError::internal(s.to_string()))?
            .into_inner();
        serde_json::from_slice(&resp.response_json)
            .map_err(|e| StructuredError::internal(format!("invalid onebot response json: {e}")))
    }

    pub async fn call_dependency(
        &mut self,
        target_plugin_id: &str,
        method: &str,
        params: &Value,
    ) -> Result<Value, StructuredError> {
        let params_json = serde_json::to_vec(params)
            .map_err(|e| StructuredError::invalid_params(e.to_string()))?;
        let req = CallDependencyRequest {
            target_plugin_id: target_plugin_id.to_string(),
            method: method.to_string(),
            params_json,
        };
        let resp = self
            .inner
            .call_dependency(Request::new(req))
            .await
            .map_err(|s| StructuredError::internal(s.to_string()))?
            .into_inner();
        if let Some(err) = resp.error {
            return Err(StructuredError::from_pb(err));
        }
        if resp.result_json.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&resp.result_json).map_err(|e| {
            StructuredError::new(
                ErrorCode::Internal,
                format!("invalid dependency result json: {e}"),
            )
        })
    }

    pub async fn get_stats(&mut self) -> Result<GetStatsResponse, StructuredError> {
        self.inner
            .get_stats(Request::new(GetStatsRequest {}))
            .await
            .map(|r| r.into_inner())
            .map_err(|s| StructuredError::internal(s.to_string()))
    }

    /// Notify host that the current command handle is effective (passed plugin-side filters).
    pub async fn report_command_effective(
        &mut self,
        trace_id: &str,
    ) -> Result<(), StructuredError> {
        let req = ReportCommandProgressRequest {
            trace_id: trace_id.to_string(),
            stage: "effective".to_string(),
        };
        self.inner
            .report_command_progress(Request::new(req))
            .await
            .map_err(|s| StructuredError::internal(s.to_string()))?;
        Ok(())
    }
}
