#![allow(clippy::result_large_err)]
//! Shared gRPC protocol and plugin runtime for NyaNyaBot.
//!
//! This crate replaces the old HashiCorp go-plugin / net-rpc transport and the
//! Go-side SDK. It intentionally contains no AmiaBot business helpers.

pub mod auth;
pub mod error;
pub mod host_client;
pub mod plugin_runtime;
pub mod readiness;
pub mod types;

pub mod pb {
    tonic::include_proto!("nyanyabot.plugin.v1");
}

pub use auth::{TOKEN_METADATA_KEY, TokenInterceptor, extract_token, require_token};
pub use error::{ErrorCode, StructuredError};
pub use host_client::HostClient;
pub use plugin_runtime::{Plugin, PluginServerState, run_plugin, run_plugin_with_host};
pub use readiness::{PROTOCOL_VERSION, Readiness, generate_token, write_readiness};
pub use types::{
    CommandListener, CommandMatch, ConfigSpec, CronListener, Descriptor, EventListener, ExportSpec,
    HandleResult, ensure_descriptor_arrays,
};

/// Convenience re-export of generated service traits/clients.
pub use pb::{
    host_service_client::HostServiceClient,
    host_service_server::{HostService, HostServiceServer},
    plugin_service_client::PluginServiceClient,
    plugin_service_server::{PluginService, PluginServiceServer},
};
