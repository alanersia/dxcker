use docker_client::{ClientError, DockerClient};
use docker_domain::ContainerAction;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ActionError {
    #[error(transparent)]
    Docker(#[from] ClientError),
}

pub async fn execute(
    client: &DockerClient,
    id: &str,
    action: ContainerAction,
) -> Result<(), ActionError> {
    client.action(id, action).await?;
    Ok(())
}
