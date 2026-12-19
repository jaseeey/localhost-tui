# localhost-tui

A terminal interface for [localhost](https://www.getlocalhost.app), the local development process manager. Start and stop
your dev servers, follow their logs and edit your projects without opening the desktop app.

- **The same projects and services.** It connects to localhost's own background daemon, so it stays in step with the
  desktop app and with coding agents that use `localhost mcp`. When an agent starts a service, you see it straight away.
- **Nothing on the graphics card.** It draws text in your terminal, which leaves your video memory for other things, such
  as a local AI model.
- **Keyboard or mouse.** Everything works with either, including scrolling and copying part of a log.
- **Services keep running.** An optional [background service](#keeping-services-running) does what leaving the desktop app
  open does.

This is an unofficial project. It isn't made or supported by localhost's author.

## Installing

You need:

- **Linux on x86_64.** macOS is untested.
- **[localhost](https://github.com/marcellosso/localhost#install) 0.6.1**, the release this is tested with. Releases from
  0.5.0 speak the same protocol, so they should work too.
- **The `localhost` command.** localhost's own `.deb` and `.rpm` packages include it. On Arch Linux and others, use its
  AppImage: open the desktop app once and choose **Settings › Agents › Use localhost in a terminal › Add to PATH**.

Then install the latest release, with your distribution's package or the script.

### Debian and Ubuntu

```sh
curl -fLO https://github.com/jaseeey/localhost-tui/releases/latest/download/localhost-tui-x86_64.deb
sudo apt install ./localhost-tui-x86_64.deb
```

### Fedora

```sh
curl -fLO https://github.com/jaseeey/localhost-tui/releases/latest/download/localhost-tui-x86_64.rpm
sudo dnf install ./localhost-tui-x86_64.rpm
```

### Arch Linux

```sh
curl -fLO https://github.com/jaseeey/localhost-tui/releases/latest/download/localhost-tui-x86_64.pkg.tar.zst
sudo pacman -U localhost-tui-x86_64.pkg.tar.zst
```

### Any other distribution

This installs it in `~/.local/bin`, without `sudo`:

```sh
curl -fsSL https://raw.githubusercontent.com/jaseeey/localhost-tui/main/install.sh | sh
```

The [script](install.sh) checks the download against its published checksum. You can also download the program yourself
from the [releases page](https://github.com/jaseeey/localhost-tui/releases).

### From source

With [Rust](https://rustup.rs) 1.90 or later:

```sh
cargo install --locked --git https://github.com/jaseeey/localhost-tui
```

Or clone it and run it from there:

```sh
git clone https://github.com/jaseeey/localhost-tui
cd localhost-tui
cargo run --release --locked
```

### Updating

Install it again the same way. The packages aren't in a repository, so your system's own updates don't include them.

To get a particular release with the script, add its version:

```sh
curl -fsSL https://raw.githubusercontent.com/jaseeey/localhost-tui/main/install.sh | sh -s -- v0.1.0
```

### Uninstalling

Turn the [keep-alive](#keeping-services-running) off, then delete the program:

| Installed with | Remove with |
|---|---|
| The script | `rm ~/.local/bin/localhost-tui` |
| apt | `sudo apt remove localhost-tui` |
| dnf | `sudo dnf remove localhost-tui` |
| pacman | `sudo pacman -R localhost-tui` |
| Cargo | `cargo uninstall localhost-tui` |

If you ever turned the keep-alive on, delete its service file too:
`rm ~/.config/systemd/user/localhost-tui.service`

Your projects belong to localhost and stay as they are.

## Getting started

Run `localhost-tui`. Your localhost projects are on the left, the selected project's services on the right, and the
selected service's logs below. `Tab` moves between the three, and the arrow keys move within them. The buttons along the
bottom show the keys for where you are.

1. Select a project, press `Tab`, and select a service.
2. Press `s` to start it, or `S` to start the whole project. `x` and `X` stop them again.
3. No projects yet? Press `a` to add one, and localhost-tui looks for services in its folder.

Before you close the desktop app, read [Keeping services running](#keeping-services-running).

## Keeping services running

localhost stops a service once nothing that needs it is connected, such as when an agent's session ends. Leaving the
desktop app open prevents that. The keep-alive does the same without a window, as a small background service. It needs
systemd.

Press `K` to turn it on or off, or click `keep-alive` at the top of the services.

- **On** starts it now and whenever you log in.
- **Off** undoes both. Your services then stop unless the desktop app or an agent is open.

**Moving from the desktop app:** quitting the app stops every running service, even with the keep-alive on. Turn the
keep-alive on, quit the app, then start your services again.

**Updating localhost:** turn the keep-alive off first. While it is connected, the old daemon keeps running and the new
version may refuse to work with it.

Turning it on writes `~/.config/systemd/user/localhost-tui.service`, which runs the copy of localhost-tui you pressed `K`
in. If you move the program, turn the keep-alive off and on again from its new place.

## Keys

| Key | Action |
|---|---|
| `Tab` `Shift+Tab` | Move between projects, services and logs |
| `↑` `↓` or `k` `j` | Move through a list, or scroll the logs when they have focus |
| `s` `x` `r` | Start, stop or restart the selected service |
| `S` `X` | Start or stop the whole project |
| `a` `e` `d` | Add, edit or delete: a project when the projects have focus, otherwise a service |
| `v` | Edit the project's variables and profiles |
| `K` | Turn the [keep-alive](#keeping-services-running) on or off |
| `PgUp` `PgDn` | Scroll the logs |
| `←` `→` | Scroll long log lines sideways when the logs have focus |
| `w` | Turn wrapping of long log lines on or off |
| `End` | Follow the newest log lines again |
| `Esc` | Clear the selected log text |
| `q` `Ctrl+C` | Quit |

Every key works wherever the focus is, unless the table says otherwise.

## Mouse

- Click a project, a service or a button.
- Turn the wheel over a list or the logs. Hold `Shift` to scroll the logs sideways.
- Drag or click a scroll bar.

### Copying from the logs

Drag over the text and let go. To select more than fits on screen, hold the mouse above or below the logs, or turn the
wheel while dragging. The log stays still while text is selected, and new lines wait below until you press `End`. A wrapped
line is copied as one line.

Copying uses `wl-copy` on Wayland or `xclip` on X11. Without them, or over SSH, it relies on your terminal supporting
clipboard access (OSC 52). To use the terminal's own selection instead, hold `Shift` in most terminals.

## Adding and editing

Forms offer the same options as the desktop app, including what a service starts after. Move with `Tab` or the arrows, tick
boxes with `Space`, save with `Ctrl+S` and leave with `Esc`.

- **Projects:** type a folder and move on. localhost-tui looks in it for services, and you tick the ones to add.
- **Secrets:** tick "secret" next to a variable to keep its value in your system's secret store. It stays hidden until you
  choose "show".
- **Deleting:** stops the services first, then removes their settings, secrets and logs. It can't be undone, but your
  project's folder isn't touched.
- **Running services:** changes apply when they restart.

## What it doesn't do

Use the desktop app to:

- merge or split the services found in a folder
- look for services in a project you already have
- import and export project files
- see projects on other machines

## Troubleshooting

**"localhost isn't installed"** means the `localhost` command isn't on your `PATH` or in `~/.local/bin`.
[Installing](#installing) says where to get it.

**"localhost … is running, but this localhost-tui supports …"** means the two speak different versions of localhost's
protocol, usually after one of them was updated. [Update localhost-tui](#updating). If that doesn't help, there may be no
release for your version of localhost yet, so please
[open an issue](https://github.com/jaseeey/localhost-tui/issues).

**The keep-alive stays on "restarting"** when it can't reach localhost. To see why, run
`journalctl --user -u localhost-tui`.

**Your terminal still uses the graphics card.** localhost-tui doesn't, but many terminals draw with it. Choose one that
draws on the CPU, such as [foot](https://codeberg.org/dnkl/foot).

## Development

```sh
cargo run
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

The tests run localhost's real daemon code on a temporary folder, and drive the real program in a pseudo-terminal with key
presses and mouse events. They don't touch your own projects. `cargo run` does use them.

To release a version, set it in `Cargo.toml`, run `cargo check` to update `Cargo.lock`, commit both, then push a matching
tag such as `v0.1.0`. GitHub tests and builds it, makes the packages, and drafts a release for you to publish.

## Licence

[MIT](LICENSE). localhost is also MIT licensed, copyright Marcel Losso. Each download includes `THIRD-PARTY-NOTICES`,
with the licences of the libraries built into the program.
