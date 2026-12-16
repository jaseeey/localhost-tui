use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use localhost_core::{ProjectLibrary, SystemSecretStore};
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event,
};
use ratatui::crossterm::execute;
use tokio::process::Command;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::mpsc::{self, UnboundedReceiver};
use tokio::sync::watch;
use tokio::time::MissedTickBehavior;

use crate::app::Action;
use crate::connection::daemon_command;
use crate::session::Session;
use crate::ui;

const KEEP_ALIVE_UNIT: &str = "localhost-tui.service";
const AUTO_SCROLL_INTERVAL: Duration = Duration::from_millis(40);
const KEEP_ALIVE_CHECK_INTERVAL: Duration = Duration::from_secs(10);

/// Runs the interface on this terminal until the user quits or the program is told to end.
pub async fn run(storage_root: &Path) -> Result<(), String> {
    let library =
        ProjectLibrary::open(storage_root, Arc::new(SystemSecretStore::new())).map_err(|err| err.message())?;
    let unreadable = library.unreadable_files().first().map(|file| format!("Couldn't read {}.", file.path));
    let mut session = Session::open(Arc::new(library), storage_root, daemon_command).await?;
    session.app.message = unreadable;
    let mut screen = Screen::open().map_err(|err| format!("Couldn't use this terminal: {err}"))?;
    show(&mut session, &mut screen.terminal).await.map_err(|err| err.to_string())
}

/// This terminal, taken over for as long as the value lives.
struct Screen {
    terminal: DefaultTerminal,
}

impl Screen {
    fn open() -> std::io::Result<Screen> {
        let screen = Screen { terminal: ratatui::try_init()? };
        execute!(std::io::stdout(), EnableMouseCapture, EnableBracketedPaste)?;
        Ok(screen)
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(std::io::stdout(), DisableBracketedPaste, DisableMouseCapture);
        ratatui::restore();
    }
}

async fn show(session: &mut Session, terminal: &mut DefaultTerminal) -> std::io::Result<()> {
    let mut input = read_input();
    let mut keep_alive = watch_keep_alive().await;
    let mut auto_scroll = tokio::time::interval(AUTO_SCROLL_INTERVAL);
    auto_scroll.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut terminate = signal(SignalKind::terminate())?;
    let mut hang_up = signal(SignalKind::hangup())?;
    loop {
        session.app.is_keep_alive_on = *keep_alive.borrow_and_update();
        terminal.draw(|frame| ui::draw(frame, &mut session.app))?;
        tokio::select! {
            event = input.recv() => {
                let Some(event) = event else { return Ok(()) };
                if handle(session, event) {
                    return Ok(());
                }
            }
            _ = session.next() => {}
            Ok(()) = keep_alive.changed() => {}
            _ = auto_scroll.tick(), if session.app.is_auto_scrolling() => session.app.auto_scroll(),
            _ = terminate.recv() => return Ok(()),
            _ = hang_up.recv() => return Ok(()),
        }
    }
}

/// Reads the terminal on a thread of its own, since reading blocks. The channel closes when the terminal goes away.
fn read_input() -> UnboundedReceiver<Event> {
    let (sender, receiver) = mpsc::unbounded_channel();
    std::thread::spawn(move || {
        while let Ok(event) = event::read() {
            if sender.send(event).is_err() {
                return;
            }
        }
    });
    receiver
}

/// Whether the keep-alive service is running, checked now and then.
async fn watch_keep_alive() -> watch::Receiver<bool> {
    let (sender, receiver) = watch::channel(is_keep_alive_active().await);
    tokio::spawn(async move {
        while !sender.is_closed() {
            tokio::time::sleep(KEEP_ALIVE_CHECK_INTERVAL).await;
            let is_active = is_keep_alive_active().await;
            sender.send_if_modified(|current| std::mem::replace(current, is_active) != is_active);
        }
    });
    receiver
}

async fn is_keep_alive_active() -> bool {
    let check = Command::new("systemctl").args(["--user", "is-active", "--quiet", KEEP_ALIVE_UNIT]).output().await;
    check.is_ok_and(|output| output.status.success())
}

/// Applies one terminal event and returns whether the user quit.
fn handle(session: &mut Session, event: Event) -> bool {
    let action = match event {
        Event::Key(key) => session.app.handle_key(key),
        Event::Mouse(mouse) => session.app.handle_mouse(mouse),
        Event::Paste(text) => {
            session.app.paste(&text);
            None
        }
        _ => None,
    };
    if let Some(action) = action {
        session.perform(action);
    }
    action == Some(Action::Quit)
}
