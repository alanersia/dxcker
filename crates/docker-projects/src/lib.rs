use docker_domain::{COMPOSE_PROJECT_LABEL, Container};
use std::collections::BTreeMap;

pub fn project_name(container: &Container) -> String {
    container
        .labels
        .get(COMPOSE_PROJECT_LABEL)
        .filter(|name| !name.is_empty())
        .cloned()
        .unwrap_or_else(|| "orphaned".into())
}

pub fn assign_projects(containers: &mut [Container]) {
    for container in containers {
        container.project = project_name(container);
    }
}

pub fn counts(containers: &[Container]) -> BTreeMap<String, usize> {
    let mut result = BTreeMap::from([("all".into(), containers.len())]);
    for container in containers {
        *result.entry(project_name(container)).or_default() += 1;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_compose_and_orphaned_containers() {
        let mut compose = Container::default();
        compose
            .labels
            .insert(COMPOSE_PROJECT_LABEL.into(), "shop".into());
        let orphan = Container::default();
        let grouped = counts(&[compose, orphan]);
        assert_eq!(grouped["all"], 2);
        assert_eq!(grouped["shop"], 1);
        assert_eq!(grouped["orphaned"], 1);
    }
}
