use super::{CoreError, CoreResult};

/// Non-secret identity returned by the self-hosted link endpoint.
#[derive(Clone, uniffi::Record)]
pub struct PitonLinkIdentity {
    pub endpoint: String,
    pub server_id: String,
    pub space_id: String,
    pub user_id: String,
    pub org_id: String,
    pub profile_id: String,
}

impl PitonLinkIdentity {
    pub(super) fn config(&self) -> CoreResult<piton_link::LinkConfig> {
        let config = piton_link::LinkConfig {
            endpoint: self.endpoint.clone(),
            protocol_version: 1,
            server_id: self.server_id.clone(),
            space_id: self.space_id.clone(),
            identity: piton_link::Identity { user_id: self.user_id.clone(), org_id: self.org_id.clone() },
        };
        config.validate().map_err(|_| invalid())?;
        if config.profile_id() != self.profile_id { return Err(invalid()); }
        Ok(config)
    }
}

fn invalid() -> CoreError {
    CoreError::InvalidArgument { message: "Invalid link identity".into() }
}

#[uniffi::export]
pub async fn verify_piton_link(endpoint: String, key: String) -> CoreResult<PitonLinkIdentity> {
    zeron_client::runtime::run(async move {
        let config = piton_link::verify(&endpoint, &key).await
            .map_err(|error| zeron_client::ClientError::Auth(error.to_string()))?;
        Ok(PitonLinkIdentity {
            profile_id: config.profile_id(),
            endpoint: config.endpoint,
            server_id: config.server_id,
            space_id: config.space_id,
            user_id: config.identity.user_id,
            org_id: config.identity.org_id,
        })
    }).await.map_err(Into::into)
}
