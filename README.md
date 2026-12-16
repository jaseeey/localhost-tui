# localhost-tui

A terminal interface for [localhost](https://github.com/marcellosso/localhost), the local development process manager.
See and edit your projects, start and stop their services, and follow their logs without opening the desktop app or using your
graphics card.

It connects to localhost's own background daemon, so it shows the same projects and services as the desktop app and the
coding agents that use `localhost mcp`. When an agent starts a service, you see it here straight away.

This is an unofficial project. It isn't made or supported by localhost's author.

```text
╭ Projects ────────────────╮╭ Services ─────────────────────── K keep-alive on ╮
│ › shop                   ││ › ● web                          running   :3000 │
│   blog                   ││   ● api                          stopped         │
│                          ││   ● worker                       stopped         │
╰──────────────────────────╯╰──────────────────────────────────────────────────╯
╭ Logs: web ───────────────────────────────────────────────────────────────────╮
│ ready in 412 ms                                                              │
│                                                                              │
╰──────────────────────────────────────────────────────────────────────────────╯
s start  x stop  r restart    a add  e edit  d delete    q quit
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
prevents that while it is open. The keep-alive does the same without a window, as a small background service.

Press `K` to turn it on or off, or click `keep-alive` at the top of the services. Turning it on starts it now and at every
login. Turning it off undoes both, so your services stop unless the desktop app or an agent is open. It needs systemd.

Turning it on writes `~/.config/systemd/user/localhost-tui.service`, which runs the copy of localhost-tui you pressed `K`
in. If you move or reinstall the program somewhere else, turn the keep-alive off and on again from there.

If you are moving from the desktop app, quitting it stops every running service. Turn the keep-alive on, quit the app,
then start your services again.

To stop everything, turn the keep-alive off and close any agents.

**Before updating localhost**, turn the keep-alive off. While it is connected, the old daemon keeps running and the new
version may refuse to work with it.

## Keys and mouse

| Key | Action |
|---|---|
| `Tab`, `Shift+Tab` | Move between panes |
| `↑` `↓` or `k` `j` | Move through a list, or scroll the logs when they have focus |
| `s` `x` `r` | Start, stop or restart the selected service |
| `S` `X` | Start or stop the whole project |
| `a` `e` `d` | Add, edit or delete a project or service, depending on which list has focus |
| `v` | Edit the project's variables and profiles |
| `PgUp` `PgDn` | Scroll the logs |
| `←` `→` | Scroll long log lines sideways when the logs have focus |
| `w` | Turn wrapping of long log lines on or off |
| `K` | Turn the [keep-alive](#keeping-services-running) on or off |
| `End` | Follow the newest log lines again |
| `Esc` | Clear the selected log text |
| `q`, `Ctrl+C` | Quit |

The buttons along the bottom are the ones for the pane with focus. Every key works from any pane.

You can also click a project, a service or any button, use the wheel over a list or the logs, and drag or click a scroll
bar. Hold `Shift` with the wheel to scroll the logs sideways.

To copy part of a log, drag over it and let go. To select more than fits on screen, hold the mouse above or below the
logs, or turn the wheel while dragging. The log stays still while text is selected, and new lines wait below until you
press `End`. A wrapped line is copied as one line.

Copying uses `wl-copy` on Wayland or `xclip` on X11. Without them, or over SSH, it relies on your terminal supporting
clipboard access (OSC 52). To use the terminal's own selection instead, hold `Shift` in most terminals.

## Adding and editing

Forms offer the same options as the desktop app, including what a service starts after. Move with `Tab` or the arrows,
tick boxes with `Space`, save with `Ctrl+S` and leave with `Esc`. The mouse works too.

- **Projects:** type a folder and move on. localhost-tui looks in it for services, and you tick the ones to add.
- **Secrets:** tick "secret" next to a variable to keep its value in your system's secret store. It stays hidden until you
  choose "show".
- **Deleting:** stops the services first, then removes their settings, secrets and logs. It can't be undone, but your
  project's folder isn't touched.
- **Running services:** changes apply when they restart.

## What it doesn't do

Use the desktop app to merge or split the services found in a folder, look for services in a project you already have, or
import and export project files. Projects on other machines aren't shown.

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
