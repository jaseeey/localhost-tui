//! The real program in a pseudo-terminal, driven by the bytes a terminal sends for keys and the mouse.

mod common;

use std::fs::Permissions;
use std::io::{Read, Write};
use std::num::NonZero;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{Daemon, PATIENCE};
use portable_pty::{Child, CommandBuilder, ExitStatus, MasterPty, PtySize, native_pty_system};

const SIZE: PtySize = PtySize { rows: 30, cols: 100, pixel_width: 0, pixel_height: 0 };
const TAB: &str = "\t";
const DOWN: &str = "\x1b[B";
const PAGE_UP: &str = "\x1b[5~";
const END: &str = "\x1b[F";
const WHEEL_UP: u8 = 64;
/// Stands in for systemd, so no test reaches the real one. It remembers one service's state and what it was told.
const SYSTEMCTL: &str = r#"#!/bin/sh
case "$2" in
    is-active) cat "$HOME/unit-state" 2>/dev/null || echo inactive; exit ;;
    enable) [ -e "$HOME/is-refusing" ] && echo "Access denied" >&2 && exit 1; echo active > "$HOME/unit-state" ;;
    disable) echo inactive > "$HOME/unit-state" ;;
esac
echo "$@" >> "$HOME/systemctl.log"
"#;

struct Screen {
    child: Box<dyn Child + Send + Sync>,
    terminal: Box<dyn MasterPty + Send>,
    input: Box<dyn Write + Send>,
    output: Arc<Mutex<Output>>,
}

struct Output {
    parser: vt100::Parser,
    raw: Vec<u8>,
}

impl Screen {
    fn open(daemon: &Daemon) -> Screen {
        install_command(daemon, "systemctl", SYSTEMCTL);
        let pty = native_pty_system().openpty(SIZE).unwrap();
        let mut command = CommandBuilder::new(env!("CARGO_BIN_EXE_localhost-tui"));
        command.env_clear();
        command.env("HOME", daemon.home());
        command.env("XDG_DATA_HOME", daemon.home());
        command.env("PATH", format!("{}:/usr/bin:/bin", daemon.home().join("bin").display()));
        command.env("WAYLAND_DISPLAY", "none");
        command.env("TERM", "xterm-256color");
        let child = pty.slave.spawn_command(command).unwrap();
        drop(pty.slave);
        let parser = vt100::Parser::new(cells(SIZE.rows), cells(SIZE.cols), 0);
        let output = Arc::new(Mutex::new(Output { parser, raw: Vec::new() }));
        let mut reader = pty.master.try_clone_reader().unwrap();
        let written = output.clone();
        std::thread::spawn(move || {
            let mut buffer = [0; 4096];
            while let Ok(count @ 1..) = reader.read(&mut buffer) {
                let mut output = written.lock().unwrap();
                output.parser.process(&buffer[..count]);
                output.raw.extend_from_slice(&buffer[..count]);
            }
        });
        let input = pty.master.take_writer().unwrap();
        let screen = Screen { child, terminal: pty.master, input, output };
        screen.wait_for("Projects");
        screen
    }

    fn text(&self) -> String {
        self.output.lock().unwrap().parser.screen().contents()
    }

    fn wait_for(&self, text: &str) {
        self.wait_until(text, |screen| screen.contains(text));
    }

    /// Waits until the row of the Service called `name` shows `state`.
    fn wait_for_state(&self, name: &str, state: &str) {
        self.wait_until(&format!("{name} {state}"), |screen| {
            screen.lines().any(|line| line.contains(&format!(" {name} ")) && line.contains(&format!(" {state} ")))
        });
    }

    fn wait_until(&self, what: &str, condition: impl Fn(&str) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !condition(&self.text()) {
            assert!(Instant::now() < deadline, "never shown: {what}\n{}", self.text());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn send(&mut self, keys: &str) {
        self.input.write_all(keys.as_bytes()).unwrap();
        self.input.flush().unwrap();
    }

    fn click(&mut self, text: &str) {
        let (column, row) = self.position_of(text);
        self.send(&format!("\x1b[<0;{column};{row}M\x1b[<0;{column};{row}m"));
    }

    fn turn_wheel(&mut self, text: &str, direction: u8) {
        let (column, row) = self.position_of(text);
        self.send(&format!("\x1b[<{direction};{column};{row}M"));
    }

    /// Where `text` first shows, counted from 1 as terminals report the mouse.
    fn position_of(&self, text: &str) -> (usize, usize) {
        self.wait_for(text);
        let screen = self.text();
        let found = screen.lines().enumerate().find_map(|(row, line)| Some((line.find(text)?, line, row)));
        let (start, line, row) = found.unwrap();
        (line[..start].chars().count() + 1, row + 1)
    }

    /// Presses the mouse on `from` and drags it to the end of `to`, without letting go.
    fn drag(&mut self, from: &str, to: &str) {
        let (column, row) = self.position_of(from);
        self.send(&format!("\x1b[<0;{column};{row}M"));
        let (column, row) = self.position_of(to);
        self.move_held_mouse(column + to.len() - 1, row);
    }

    fn move_held_mouse(&mut self, column: usize, row: usize) {
        self.send(&format!("\x1b[<32;{column};{row}M"));
    }

    fn release_mouse(&mut self) {
        self.send("\x1b[<0;1;1m");
    }

    fn resize(&self, rows: u16, cols: u16) {
        self.output.lock().unwrap().parser.screen_mut().set_size(cells(rows), cells(cols));
        self.terminal.resize(PtySize { rows, cols, ..SIZE }).unwrap();
    }

    fn wait_for_exit(&mut self) -> ExitStatus {
        let deadline = Instant::now() + PATIENCE;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            assert!(Instant::now() < deadline, "it never exited");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Checks that the program, once ended, gave the terminal back as it was.
    fn assert_restored(&self) {
        let sequences = [
            ("mouse capture", "\x1b[?1000l"),
            ("marking pastes", "\x1b[?2004l"),
            ("the alternate screen", "\x1b[?1049l"),
        ];
        for (what, sequence) in sequences {
            let deadline = Instant::now() + PATIENCE;
            while !String::from_utf8_lossy(&self.output.lock().unwrap().raw).contains(sequence) {
                assert!(Instant::now() < deadline, "{what} was left on");
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn cells(count: u16) -> NonZero<u16> {
    NonZero::new(count).unwrap()
}

fn shop() -> Daemon {
    let daemon = Daemon::start();
    daemon
        .add_project("shop", &[("web", "echo hello from web; sleep 1000"), ("api", "echo hello from api; sleep 1000")]);
    daemon
}

#[test]
fn the_keyboard_runs_a_service_from_start_to_stop() {
    let daemon = shop();
    let mut screen = Screen::open(&daemon);

    screen.send(TAB);
    screen.send(DOWN);
    screen.wait_for("Logs: api");
    screen.send("s");
    screen.wait_for_state("api", "running");
    screen.wait_for("hello from api");
    screen.wait_for_state("web", "stopped");

    screen.send("x");
    screen.wait_for_state("api", "stopped");

    screen.send("q");
    assert!(screen.wait_for_exit().success());
}

#[test]
fn the_mouse_runs_a_service_from_start_to_stop() {
    let daemon = shop();
    let mut screen = Screen::open(&daemon);

    screen.click("api");
    screen.wait_for("Logs: api");
    screen.click("s start");
    screen.wait_for_state("api", "running");
    screen.wait_for("hello from api");

    screen.click("x stop");
    screen.wait_for_state("api", "stopped");

    screen.click("q quit");
    assert!(screen.wait_for_exit().success());
}

#[test]
fn stopping_a_project_can_be_cancelled_then_confirmed() {
    let daemon = shop();
    let mut screen = Screen::open(&daemon);
    screen.send("S");
    screen.wait_for_state("web", "running");
    screen.wait_for_state("api", "running");

    screen.send("X");
    screen.click("n No");
    screen.wait_until("the question gone", |text| !text.contains("Stop every service"));
    screen.wait_for_state("web", "running");

    screen.send("X");
    screen.click("y Yes");
    screen.wait_for_state("web", "stopped");
    screen.wait_for_state("api", "stopped");
}

#[test]
fn the_keep_alive_turns_on_from_the_keyboard_and_off_from_the_mouse() {
    let daemon = shop();
    let mut screen = Screen::open(&daemon);
    screen.wait_for("K keep-alive off");

    screen.send("K");
    screen.wait_for("K keep-alive on");
    let unit = std::fs::read_to_string(daemon.home().join(".config/systemd/user/localhost-tui.service")).unwrap();
    let command = format!("ExecStart=\"{}\" keep-alive\n", env!("CARGO_BIN_EXE_localhost-tui"));
    assert!(unit.contains(&command), "{unit}");

    screen.click("K keep-alive");
    screen.click("n No");
    screen.wait_until("the question gone", |text| !text.contains("now and at login"));
    screen.wait_for("K keep-alive on");
    screen.click("K keep-alive");
    screen.click("y Yes");
    screen.wait_for("K keep-alive off");

    let orders = std::fs::read_to_string(daemon.home().join("systemctl.log")).unwrap();
    let unit = "localhost-tui.service";
    assert_eq!(orders, format!("--user daemon-reload\n--user enable --now {unit}\n--user disable --now {unit}\n"));
}

#[test]
fn says_why_the_keep_alive_could_not_be_turned_on() {
    let daemon = shop();
    std::fs::write(daemon.home().join("is-refusing"), "").unwrap();
    let mut screen = Screen::open(&daemon);
    screen.wait_for("K keep-alive off");

    screen.send("K");

    screen.wait_for("Couldn't turn the keep-alive on: Access denied");
    screen.wait_for("K keep-alive off");
}

#[test]
fn quitting_straight_away_still_turns_the_keep_alive_on() {
    let daemon = shop();
    let mut screen = Screen::open(&daemon);
    screen.wait_for("K keep-alive off");

    screen.send("Kq");

    assert!(screen.wait_for_exit().success());
    assert_eq!(std::fs::read_to_string(daemon.home().join("unit-state")).unwrap(), "active\n");
}

/// A Daemon whose one Service prints `line 0.` to `line 199.`
fn counting_shop() -> Daemon {
    let daemon = Daemon::start();
    daemon.add_project("shop", &[("web", "for n in $(seq 0 199); do echo line $n.; done; sleep 1000")]);
    daemon
}

#[test]
fn keys_and_the_wheel_scroll_the_log() {
    let daemon = counting_shop();
    let mut screen = Screen::open(&daemon);
    screen.send("s");
    screen.wait_for("line 199.");

    screen.turn_wheel("line 190.", WHEEL_UP);
    screen.wait_until("older lines by wheel", |text| !text.contains("line 199.") && text.contains("line 190."));

    for _ in 0..5 {
        screen.send(PAGE_UP);
    }
    screen.wait_for("line 140.");

    screen.send(END);
    screen.wait_for("line 199.");
}

#[test]
fn resizing_redraws_the_screen() {
    let daemon = shop();
    let screen = Screen::open(&daemon);

    screen.resize(5, 20);
    screen.wait_for("Terminal too small");

    screen.resize(SIZE.rows, SIZE.cols);
    screen.wait_for("Logs: web");
    screen.wait_for("q quit");
}

#[test]
fn the_terminal_is_restored_on_quit_and_sigterm() {
    let daemon = shop();

    let mut screen = Screen::open(&daemon);
    screen.send("q");
    assert!(screen.wait_for_exit().success());
    screen.assert_restored();

    let mut screen = Screen::open(&daemon);
    let process_id = screen.child.process_id().unwrap().to_string();
    assert!(std::process::Command::new("kill").args(["-TERM", &process_id]).status().unwrap().success());
    assert!(screen.wait_for_exit().success());
    screen.assert_restored();
}

#[test]
fn dragging_over_the_log_copies_just_that_text() {
    let daemon = counting_shop();
    let copied = fake_wl_copy(&daemon);
    let mut screen = Screen::open(&daemon);
    screen.send("s");
    screen.wait_for("line 199.");

    screen.drag("line 195.", "line 197.");
    screen.release_mouse();

    screen.wait_for("Copied 3 lines");
    wait_for_file(&copied, "line 195.\nline 196.\nline 197.");
    let raw = String::from_utf8_lossy(&screen.output.lock().unwrap().raw).into_owned();
    assert!(raw.contains("\x1b]52;c;bGluZSAxOTUuCmxpbmUgMTk2LgpsaW5lIDE5Ny4="), "the terminal wasn't asked to copy");
}

#[test]
fn the_log_scroll_bar_is_dragged_by_mouse() {
    let daemon = counting_shop();
    let mut screen = Screen::open(&daemon);
    screen.send("s");
    screen.wait_for("line 199.");

    let (column, row) = screen.position_of("█");
    screen.send(&format!("\x1b[<0;{column};{row}M"));
    screen.move_held_mouse(column, 1);
    screen.release_mouse();

    screen.wait_for("line 1.");
    screen.wait_for("paused");
}

#[test]
fn long_log_lines_scroll_sideways_and_wrap() {
    let daemon = Daemon::start();
    let command = "printf 'start %0150d finish\\n' 0; sleep 1000";
    daemon.add_project("shop", &[("web", command)]);
    let mut screen = Screen::open(&daemon);
    screen.send("s");
    screen.wait_for("start 000");
    assert!(!screen.text().contains("finish"));

    let (column, row) = screen.position_of("█");
    screen.send(&format!("\x1b[<0;{column};{row}M"));
    screen.move_held_mouse(100, row);
    screen.release_mouse();
    screen.wait_for("finish");
    assert!(!screen.text().contains("start 000"));

    screen.click("w wrap");
    screen.wait_for("w unwrap");
    screen.wait_for("start 000");
    screen.wait_for("finish");
    screen.send("w");
    screen.wait_for("w wrap");
    screen.wait_until("one row", |text| !text.contains("finish"));
}

#[test]
fn holding_the_mouse_above_the_log_selects_lines_that_were_out_of_sight() {
    let daemon = counting_shop();
    let copied = fake_wl_copy(&daemon);
    let mut screen = Screen::open(&daemon);
    screen.send("s");
    screen.wait_for("line 199.");
    assert!(!screen.text().contains("line 150."));

    screen.drag("line 199.", "line 199.");
    screen.move_held_mouse(2, 1);
    screen.wait_for("line 150.");
    screen.release_mouse();

    screen.wait_for("Copied");
    let text = wait_for_file(&copied, "line 150.\nline 151.\n");
    assert!(text.ends_with("line 198.\nl"), "{text}");
}

/// Puts a `wl-copy` on the program's PATH that writes to the returned file, not the real clipboard.
fn fake_wl_copy(daemon: &Daemon) -> PathBuf {
    let copied = daemon.home().join("copied");
    install_command(daemon, "wl-copy", &format!("#!/bin/sh\ncat > '{}'\n", copied.display()));
    copied
}

/// Puts a script on the program's PATH, ahead of any real command called `name`.
fn install_command(daemon: &Daemon, name: &str, script: &str) {
    let folder = daemon.home().join("bin");
    std::fs::create_dir_all(&folder).unwrap();
    let command = folder.join(name);
    std::fs::write(&command, script).unwrap();
    std::fs::set_permissions(&command, Permissions::from_mode(0o755)).unwrap();
}

fn wait_for_file(path: &Path, text: &str) -> String {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let contents = std::fs::read_to_string(path).unwrap_or_default();
        if contents.contains(text) {
            return contents;
        }
        assert!(Instant::now() < deadline, "never copied: {text}\n{contents}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

const CTRL_S: &str = "\x13";

#[test]
fn a_service_is_added_with_a_dependency_by_keyboard_paste_and_mouse() {
    let daemon = shop();
    let mut screen = Screen::open(&daemon);

    screen.send(TAB);
    screen.send("a");
    screen.wait_for("New service in shop");
    screen.send("worker");
    screen.click("npm run dev");
    screen.send("\x1b[200~echo hello from worker; sleep 1000\n\x1b[201~");
    screen.wait_for("echo hello from worker");
    screen.click("[ ] api");
    screen.wait_for("[x] api");
    screen.send(CTRL_S);
    screen.wait_for("Saved worker");
    screen.wait_for("Logs: worker");

    screen.send("s");
    screen.wait_for("hello from worker");
    screen.wait_for_state("api", "running");
    screen.wait_for_state("web", "stopped");
}

#[test]
fn a_service_is_edited_then_deleted_by_mouse() {
    let daemon = shop();
    let mut screen = Screen::open(&daemon);
    screen.click("api");
    screen.wait_for("Logs: api");

    screen.click("e edit");
    screen.wait_for("Edit api in shop");
    screen.send("-two");
    screen.click("Esc cancel");
    screen.click("n No");
    screen.click("Ctrl+S save");
    screen.wait_for_state("api-two", "stopped");

    screen.click("d delete");
    screen.wait_for("Delete api-two?");
    screen.click("y Yes");
    screen.wait_until("the service gone", |text| !text.contains("api-two"));
    screen.wait_for("Logs: web");
}
