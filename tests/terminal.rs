//! The real program in a pseudo-terminal, driven by the bytes a terminal sends for keys and the mouse.

mod common;

use std::io::{Read, Write};
use std::num::NonZero;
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
        let pty = native_pty_system().openpty(SIZE).unwrap();
        let mut command = CommandBuilder::new(env!("CARGO_BIN_EXE_localhost-tui"));
        command.env_clear();
        command.env("HOME", daemon.home());
        command.env("XDG_DATA_HOME", daemon.home());
        command.env("PATH", "/usr/bin:/bin");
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
        for (what, sequence) in [("mouse capture", "\x1b[?1000l"), ("the alternate screen", "\x1b[?1049l")] {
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
fn keys_and_the_wheel_scroll_the_log() {
    let daemon = Daemon::start();
    daemon.add_project("shop", &[("web", "for n in $(seq 0 199); do echo line $n.; done; sleep 1000")]);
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
