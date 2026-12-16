# localhost-tui

A terminal interface for [localhost](https://github.com/marcellosso/localhost), the local development process manager.
See your projects, start and stop their services, and follow their logs without opening the desktop app or using your
graphics card.

It connects to localhost's own background daemon, so it shows the same projects and services as the desktop app and the
coding agents that use `localhost mcp`. When an agent starts a service, you see it here straight away.

This is an unofficial project. It isn't made or supported by localhost's author.

```text
┌ Projects ───────────────┐┌ Services ─────────────────────────────────────────┐
│> shop                   ││> web                               running  :3000 │
│  blog                   ││  api                               stopped        │
└─────────────────────────┘└───────────────────────────────────────────────────┘
┌ Logs: web ───────────────────────────────────────────────────────────────────┐
│ready in 412 ms                                                               │
│                                                                              │
└──────────────────────────────────────────────────────────────────────────────┘
s start  x stop  r restart  S start all  X stop all  q quit
```

## Requirements

- Linux. macOS is untested.
- [localhost](https://www.getlocalhost.app) 0.6.1. Another release works only if it speaks the same protocol, and
  localhost-tui tells you when it doesn't.
- Rust 1.90 or later, to build it.

## Installing

From a copy of this repository:

```sh
cargo install --locked --path .
```

Then run `localhost-tui`.

### Keeping services running

localhost stops services once nothing that needs them is connected, such as when an agent's session ends. The desktop app
prevents that while it is open. The keep-alive does the same without a window:

```sh
mkdir -p ~/.config/systemd/user
cp systemd/localhost-tui.service ~/.config/systemd/user/
systemctl --user enable --now localhost-tui
```

If you are moving from the desktop app, quitting it stops every running service. Turn the keep-alive on, quit the app,
then start your services again.

To stop everything, run `systemctl --user stop localhost-tui` and close any agents.

**Before updating localhost**, stop the keep-alive. While it is connected, the old daemon keeps running and the new
version may refuse to work with it.

## Keys and mouse

| Key | Action |
|---|---|
| `Tab`, `Shift+Tab` | Move between panes |
| `↑` `↓` or `k` `j` | Move through a list, or scroll the logs when they have focus |
| `s` `x` `r` | Start, stop or restart the selected service |
| `S` `X` | Start or stop the whole project |
| `PgUp` `PgDn` | Scroll the logs |
| `←` `→` | Scroll long log lines sideways when the logs have focus |
| `End` | Follow the newest log lines again |
| `Esc` | Clear the selected log text |
| `q`, `Ctrl+C` | Quit |

You can also click a project, a service or any button, and use the wheel over a list or the logs.

To copy part of a log, drag over it and let go. To select more than fits on screen, hold the mouse above or below the
logs, or turn the wheel while dragging. The log stays still while text is selected, and new lines wait below until you
press `End`.

Copying uses `wl-copy` on Wayland or `xclip` on X11. Without them, or over SSH, it relies on your terminal supporting
clipboard access (OSC 52). To use the terminal's own selection instead, hold `Shift` in most terminals.

## What it doesn't do

Add and edit projects, services and secrets in the desktop app, or ask your agent to add a project over MCP. Projects on
other machines aren't shown.

## Graphics memory

localhost-tui never uses the graphics card, but your terminal might. For the lowest use, choose a terminal that draws on
the CPU, such as [foot](https://codeberg.org/dnkl/foot).

## Development

```sh
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

The tests run localhost's real daemon code on a temporary folder, and drive the real program in a pseudo-terminal with key
presses and mouse events. They don't touch your own projects.

## Licence

[MIT](LICENSE). localhost is also MIT licensed, copyright Marcel Losso.
