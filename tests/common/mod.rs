#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use localhost_core::remote::{Client, Remote, shared};
use localhost_core::{
    Id, Key, MemorySecretStore, NewService, Origin, Project, ProjectLibrary, ServiceManagerOptions, ServiceState,
    StopPolicy,
};
use localhost_tui::app::App;
use localhost_tui::session::Session;
use tempfile::TempDir;
use tokio::runtime::Runtime;
use tokio::sync::oneshot;

/// How long a test waits for something before it fails instead of hanging.
pub const PATIENCE: Duration = Duration::from_secs(20);

/// localhost's real daemon, serving a temporary storage root from this process. It has a runtime of its own, so stopping
/// it closes its connections, as a daemon's process ending would.
pub struct Daemon {
    home: TempDir,
    root: PathBuf,
    library: Arc<ProjectLibrary>,
    serving: Option<Serving>,
}

struct Serving {
    runtime: Runtime,
    stop: oneshot::Sender<()>,
    stopped: std::sync::mpsc::Receiver<()>,
}

impl Daemon {
    pub fn start() -> Daemon {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join("localhost");
        let library = Arc::new(open_library(&root));
        let mut daemon = Daemon { home, root, library, serving: None };
        daemon.serve();
        daemon
    }

    /// Serves the same storage root, again after `stop`.
    pub fn serve(&mut self) {
        let runtime = Runtime::new().unwrap();
        let root = self.root.clone();
        let (stop, told_to_stop) = oneshot::channel();
        let (ended, stopped) = std::sync::mpsc::channel();
        let listener = {
            let _entered = runtime.enter();
            shared::bind(&root).unwrap()
        };
        runtime.spawn(async move {
            let shutdown = async {
                let _ = told_to_stop.await;
            };
            shared::serve(listener, &root, options(), PATIENCE, shutdown).await;
            let _ = ended.send(());
        });
        self.serving = Some(Serving { runtime, stop, stopped });
    }

    /// Stops every Run, then closes every connection.
    pub fn stop(&mut self) {
        let Some(Serving { runtime, stop, stopped }) = self.serving.take() else { return };
        let _ = stop.send(());
        let _ = stopped.recv_timeout(PATIENCE);
        runtime.shutdown_background();
    }

    /// The folder to use as `XDG_DATA_HOME`, so a real program finds this daemon.
    pub fn home(&self) -> &Path {
        self.home.path()
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn library(&self) -> Arc<ProjectLibrary> {
        self.library.clone()
    }

    /// Adds a Project with `services`, each a Key and its command line.
    pub fn add_project(&self, key: &str, services: &[(&str, &str)]) -> Project {
        let folder = self.home.path().join("code").join(key);
        std::fs::create_dir_all(&folder).unwrap();
        let services = services.iter().map(|(key, command)| NewService::new(*key, self::key(key), *command)).collect();
        self.library.add_project(key, self::key(key), folder.to_str().unwrap(), services, Origin::MainWindow).unwrap()
    }

    /// Another client of the daemon, with the Projects sent.
    pub async fn connect(&self, client: Client) -> Remote {
        let remote = shared::connect(&self.root, client, None).await.unwrap();
        remote.set_projects(self.library.projects(), Default::default()).await.unwrap();
        remote
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Reads a storage root as another localhost client would.
pub fn open_library(root: &Path) -> ProjectLibrary {
    std::fs::create_dir_all(root).unwrap();
    ProjectLibrary::open(root, Arc::new(MemorySecretStore::new())).map_err(|err| err.message()).unwrap()
}

/// The interface's session with `daemon`.
pub async fn open(daemon: &Daemon) -> Session {
    Session::open(Arc::new(open_library(daemon.root())), daemon.root(), |_| None).await.unwrap()
}

/// Applies updates until `condition` holds.
pub async fn until(session: &mut Session, what: &str, mut condition: impl FnMut(&mut App) -> bool) {
    let met = async {
        while !condition(&mut session.app) {
            session.next().await;
        }
    };
    tokio::time::timeout(PATIENCE, met).await.unwrap_or_else(|_| panic!("never happened: {what}"));
}

pub async fn wait_for(remote: &Remote, service_id: Id, state: ServiceState) {
    let reached = async {
        while remote.status(service_id).state != state {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(PATIENCE, reached).await.unwrap_or_else(|_| panic!("the Service never became {state:?}"));
}

fn key(text: &str) -> Key {
    Key::new(text).unwrap()
}

fn options() -> ServiceManagerOptions {
    let environment = [("PATH", "/usr/bin:/bin"), ("HOME", "/"), ("SHELL", "/bin/sh")];
    ServiceManagerOptions {
        base_environment: environment.map(|(name, value)| (name.to_string(), value.to_string())).into(),
        grace_period: Duration::from_millis(300),
        stop_policy: StopPolicy {
            interrupt_timeout: Duration::from_millis(500),
            terminate_timeout: Duration::from_millis(500),
        },
        ..ServiceManagerOptions::default()
    }
}
