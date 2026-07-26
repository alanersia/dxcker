use docker_domain::{Container, ContainerState, DockerEvent, HealthStatus};

pub enum Transition {
    Updated,
    Removed,
    Ignored,
}

pub fn apply(container: &mut Container, event: &DockerEvent) -> Transition {
    match event.action.as_str() {
        "start" => container.state = ContainerState::Running,
        "stop" | "die" => container.state = ContainerState::Exited,
        "restart" => container.state = ContainerState::Restarting,
        "pause" => container.state = ContainerState::Paused,
        "unpause" => container.state = ContainerState::Running,
        "health_status: healthy" => container.health = HealthStatus::Healthy,
        "health_status: unhealthy" => container.health = HealthStatus::Unhealthy,
        "health_status: starting" => container.health = HealthStatus::Starting,
        "destroy" | "remove" => return Transition::Removed,
        _ => return Transition::Ignored,
    }
    Transition::Updated
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applies_docker_transitions() {
        let mut c = Container::default();
        for (action, state) in [
            ("start", ContainerState::Running),
            ("pause", ContainerState::Paused),
            ("unpause", ContainerState::Running),
            ("restart", ContainerState::Restarting),
            ("die", ContainerState::Exited),
        ] {
            assert!(matches!(
                apply(
                    &mut c,
                    &DockerEvent {
                        container_id: "1".into(),
                        action: action.into()
                    }
                ),
                Transition::Updated
            ));
            assert_eq!(c.state, state);
        }
        apply(
            &mut c,
            &DockerEvent {
                container_id: "1".into(),
                action: "health_status: unhealthy".into(),
            },
        );
        assert_eq!(c.health, HealthStatus::Unhealthy);
        assert!(matches!(
            apply(
                &mut c,
                &DockerEvent {
                    container_id: "1".into(),
                    action: "destroy".into()
                }
            ),
            Transition::Removed
        ));
    }
}
