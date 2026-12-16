//! Projects and statuses for unit tests, made without touching the disk or a daemon.

use std::sync::Arc;
use std::time::SystemTime;

use localhost_core::{
    Id, Key, MemorySecretStore, NewService, Origin, Project, ProjectLibrary, Run, ServiceState, ServiceStatus,
};

/// `shop`, with `web` on port 3000 and `api`, then `blog`, with `site`.
pub fn projects() -> Vec<Project> {
    let mut web = service("web");
    web.port = Some(3000);
    vec![project("shop", vec![web, service("api")]), project("blog", vec![service("site")])]
}

pub fn project(name: &str, services: Vec<NewService>) -> Project {
    let library = ProjectLibrary::mirror(Arc::new(MemorySecretStore::new()));
    let folder = std::env::temp_dir();
    library.add_project(name, Key::new(name).unwrap(), folder.to_str().unwrap(), services, Origin::MainWindow).unwrap()
}

pub fn service(name: &str) -> NewService {
    NewService::new(name, Key::new(name).unwrap(), "true")
}

pub fn running(service_id: Id, port: Option<u16>) -> ServiceStatus {
    let mut status = ServiceStatus::never_run(service_id);
    status.state = ServiceState::Running;
    status.run = Some(Run {
        id: Id::new(),
        service_id,
        origin: Origin::Agent,
        started_at: SystemTime::now(),
        ended_at: None,
        termination: None,
        failure: None,
        stop_origin: None,
        was_force_killed: false,
        port,
        port_change: None,
        is_port_unresponsive: false,
        detected_url: None,
    });
    status
}
