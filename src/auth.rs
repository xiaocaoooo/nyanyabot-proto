use tonic::metadata::MetadataValue;
use tonic::service::Interceptor;
use tonic::{Request, Status};

pub const TOKEN_METADATA_KEY: &str = "x-nyanyabot-token";

#[derive(Clone, Debug)]
pub struct TokenInterceptor {
    token: String,
}

impl TokenInterceptor {
    pub fn new(token: impl Into<String>) -> Self {
        Self {
            token: token.into(),
        }
    }

    pub fn token(&self) -> &str {
        &self.token
    }
}

impl Interceptor for TokenInterceptor {
    fn call(&mut self, mut request: Request<()>) -> Result<Request<()>, Status> {
        let value = MetadataValue::try_from(self.token.as_str())
            .map_err(|_| Status::internal("invalid auth token metadata"))?;
        request.metadata_mut().insert(TOKEN_METADATA_KEY, value);
        Ok(request)
    }
}

pub fn extract_token<T>(request: &Request<T>) -> Option<String> {
    request
        .metadata()
        .get(TOKEN_METADATA_KEY)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}

#[allow(clippy::result_large_err)]
pub fn require_token<T>(request: &Request<T>, expected: &str) -> Result<(), Status> {
    match extract_token(request) {
        Some(got) if got == expected => Ok(()),
        Some(_) => Err(Status::unauthenticated("invalid plugin token")),
        None => Err(Status::unauthenticated("missing plugin token")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tonic::Request;

    #[test]
    fn require_token_accepts_matching_metadata() {
        let mut req = Request::new(());
        req.metadata_mut()
            .insert(TOKEN_METADATA_KEY, MetadataValue::try_from("abc").unwrap());
        assert!(require_token(&req, "abc").is_ok());
        assert!(require_token(&req, "nope").is_err());
    }

    #[test]
    fn extract_token_none_without_metadata() {
        let req = Request::new(());
        assert!(extract_token(&req).is_none());
        assert!(require_token(&req, "x").is_err());
    }
}
