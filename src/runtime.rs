use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use localhost_core::{ProjectLibrary, SystemSecretStore};
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event,
};
use ratatui::crossterm::execute;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::mpsc::{self, UnboundedReceiver};
use tokio::time::MissedTickBehavior;

use crate::app::Action;
use crate::connection::daemon_command;
use crate::keep_alive_unit::{KeepAliveUnit, Update};
use crate::session::Session;
use crate::ui;

const AUTO_SCROLL_INTERVAL: Duration = Duration::from_millis(40);

/// Runs the interface on this terminal until the user quits or the program is told to end.
pub async fn run(storage_root: &Path) -> Result<(), String> {
    let library =
        ProjectLibrary::open(storage_root, Arc::new(SystemSecretStore::new())).map_err(|err| err.message())?;
    let unreadable = library.unreadable_files().first().map(|file| format!("Couldn't read {}.", file.path));
    let mut session = Session::open(Arc::new(library), storage_root, daemon_command).await?;
    session.app.message = unreadable;
    let mut screen = Screen::open().map_err(|err| format!("Couldn't use this terminal: {err}"))?;
    let mut keep_alive = KeepAliveUnit::watch();
    let shown = show(&mut session, &mut keep_alive, &mut screen.terminal).await;
    drop(screen);
    keep_alive.finish().await;
    shown.map_err(|err| err.to_string())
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

async fn show(
    session: &mut Session,
    keep_alive: &mut KeepAliveUnit,
    terminal: &mut DefaultTerminal,
) -> std::io::Result<()> {
    let mut input = read_input();
    let mut auto_scroll = tokio::time::interval(AUTO_SCROLL_INTERVAL);
    auto_scroll.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut terminate = signal(SignalKind::terminate())?;
    let mut hang_up = signal(SignalKind::hangup())?;
    loop {
        terminal.draw(|frame| ui::draw(frame, &mut session.app))?;
        tokio::select! {
            event = input.recv() => {
                let Some(event) = event else { return Ok(()) };
                if handle(session, keep_alive, event) {
                    return Ok(());
                }
            }
            _ = session.next() => {}
            Some(update) = keep_alive.next() => match update {
                Update::Status(status) => session.app.keep_alive = status,
                Update::Failed(problem) => session.app.message = Some(problem),
            },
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

/// Applies one terminal event and returns whether the user quit.
fn handle(session: &mut Session, keep_alive: &KeepAliveUnit, event: Event) -> bool {
    let action = match event {
        Event::Key(key) => session.app.handle_key(key),
        Event::Mouse(mouse) => session.app.handle_mouse(mouse),
        Event::Paste(text) => {
            session.app.paste(&text);
            None
        }
        _ => None,
    };
    match action {
        Some(Action::TurnKeepAlive(is_on)) => keep_alive.turn(is_on),
        Some(action) => session.perform(action),
        None => {}
    }
    action == Some(Action::Quit)
}
