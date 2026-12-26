# Devtools command

The `rxui` command shows, drives and measures a running application from a shell. It is
for scripts and coding agents. For a window with the same data, see the
[inspector](inspector.md). It works on macOS and Linux, not on Windows.

For `rxui new` and `rxui bundle`, see the [first program](guide.md#the-first-program).
Those commands also work on Windows and do not need the `devtools` feature.

## Turning it on

The application needs the `devtools` feature of `rxui`, and `RXUI_DEVTOOLS=1` when it
starts:

```sh
cargo install --locked --path crates/rxui-cli
RXUI_DEVTOOLS=1 cargo run -p rxui --example gallery --features devtools
```

The inspector does not have to be installed. Then, in another shell:

```console
$ rxui windows
"gallery" pid 87610
  window 1 "Gallery" 1120x760 scale 2
$ rxui click tab Data
$ rxui wait
$ rxui screenshot -o data.png
```

With several applications, choose one with `--app` and its name or pid. With several
windows, choose one with `--window` and its number.

## Commands

| Command | Result |
| --- | --- |
| `windows` | Running applications and their windows |
| `tree [element]` | Roles, names, keys, bounds and state. `--all` adds plain containers |
| `inspect <element>` | One element with its padding, border, margin, parents and problems |
| `why <element>` | Where it is from, why it has its size, its properties with their sources, and its last changes |
| `values [name]` | The values of the application, with the place that made them, their followers, and how often they were set. It does not show what is in them |
| `updates` | Recent frames with their causes and what they changed, or those of the coming seconds with `--for` |
| `problems` | The [problems](inspector.md#problems) that the inspector lists |
| `screenshot [element] -o <file.png>` | The window as the application draws it, with overlays |
| `click <element>` | `--right`, `--middle` and `--double` change the click |
| `type <text>` | `--into <element>` clicks it first, `--clear` replaces the value |
| `key <keys>...` | Keys such as `enter`, `primary+shift+p` or `ctrl+k ctrl+s` |
| `scroll [element]` | `--by <x,y>`, `--to top`, `bottom`, `left` or `right`, or `--into-view` |
| `drag <element>` | `--by <x,y>` or `--to <element>` |
| `resize <width> <height>` | Resizes the window itself |
| `wait` | Returns once the application has settled |
| `frames` | Times of recent frames, or of the coming seconds with `--for` |
| `mcp` | Serves these commands to a [coding agent](#coding-agents) |

`rxui --help` lists every option. `--json` prints JSON. The exit code is 1 if a command
fails and 2 for a wrong command line. Sizes and positions are in logical pixels.

`scroll` and `drag` take `--over <seconds>` to spread the motion, and `--frames` to
measure the frames meanwhile:

```console
$ rxui scroll 'table "Values"' --to bottom --over 1.5 --frames
```

## Naming an element

Use the role and the accessible name, as a user would: `button "Save"`. These work too:

| Text | Element |
| --- | --- |
| `button` | The only one with this role |
| `"Save"` | The only one with this name |
| `#save` or `button #save` | The one with this key |
| `e12` | The one with this id in the output of `tree` |
| `120,40` | A position in the window, for `click` and `drag` |

The name has to match exactly. If several elements match, the command fails and lists
them. An id stays the same as long as the element is mounted. A virtual list mounts only
the rows near the visible ones.

## Input

Clicks, keys, scrolling and drags take the path of native input, so hit testing, focus,
pointer capture and shortcuts behave as for a user. A click on an element that is
disabled, covered or out of view fails and says so.

- The application is told that its window has focus. The window does not move to the
  front and does not take the keyboard from the application you are using.
- Your own mouse over the window interferes.
- Native menus and dialogs belong to the operating system, so the command cannot reach
  them.
- `type` sends one key for each character. It does not use an input method.

### While the inspector is open

The [inspector](inspector.md) has a window of its own. No command lists it, reads it or gives input to it.
`screenshot` shows its mark in the window of the application.

## Waiting

`wait` returns when nothing waits for a frame, no result of a finished task waits for
its delivery and no animation runs that comes to an end. It fails after `--timeout` seconds, 5 by
default, and names what is pending.

- A window that has drawn every frame for two seconds counts as endless. `wait` names
  the window and no longer waits for it.
- Running background tasks are reported. `--tasks` waits for them.
- `wait` does not wait for timers, such as those of `cx.after`.
- An open menu may still fade in after a click. Run `wait` before `screenshot`.

`wait` also waits for the application to start and to open its window.

## Who can connect

- Nothing listens unless the application has the `devtools` feature and starts with
  `RXUI_DEVTOOLS=1`.
- The connection is a Unix socket, `/tmp/rxui-<user id>/<pid>.sock`. Its directory has
  mode 700 and the socket has mode 600. The application refuses a directory that belongs
  to somebody else, that others can enter or that is a link. There is no TCP port.
- Every process of the same user can connect, and so can root. A connected client can do
  what the user can do in the application, and can read its screen. Do not set the
  variable for an application that handles data you would not show to those processes.
- Values of text inputs are left out unless you ask with `--values`. Values of password
  inputs are never included. Other text on the screen, such as labels, is included, and
  a screenshot shows whatever the window shows.
- A request is at most 64 KiB, 8 clients can connect at a time, and a client that sends
  or reads nothing for 30 seconds is dropped. Malformed requests get an error.

## Effect on the application

Each client has its own thread. The UI thread runs one short job at a time between
events, so a slow client does not hold a frame. While the setting is on, the
application records its frame times. Without the setting, the feature reads one
environment variable at the start.

With the setting, a frame also records its causes. [The inspector](inspector.md#effect-on-the-application)
has the numbers.

`tree`, `inspect` and commands that search for an element visit the whole tree once. A
screenshot draws the window once more. Its frames are not part of `frames`.

## Coding agents

`rxui mcp` offers the commands as tools of the
[Model Context Protocol](https://modelcontextprotocol.io) over standard input and output.
Most agents take a configuration like this one, under their own file name:

```json
{
  "mcpServers": {
    "rxui": { "command": "rxui", "args": ["mcp"] }
  }
}
```

If the agent does not find `rxui`, write the full path of the command. The agent starts the
application itself, with `RXUI_DEVTOOLS=1`, or uses one that runs already. The server is one
more client of the same socket, so [who can connect](#who-can-connect) does not change.

There is one tool for each command, with the same name. They differ from the command line
in these ways:

- `app` and `window` choose one of several, as `--app` and `--window` do.
- `click`, `type`, `key`, `scroll`, `drag` and `resize` wait up to 5 seconds for the
  application to settle, and report it. If it does not settle, the input has still happened.
- `screenshot` returns a PNG image and writes no file. On a display with scale 2 or
  another whole number, one image pixel is one logical pixel, so a position in the image
  works in `click`. `full` keeps all pixels.
- A text result has at most 20,000 bytes. A larger `tree` stops at the deepest level that
  fits, and its first line says so. `element` lists the inside of one element.
- `frames` gives the summary only, not every frame.
- `values` includes the values of text inputs, and never those of password inputs.

A command that fails gives a tool result with `isError`. If several elements match, it
lists them with their ids. Calls run one after another. A cancelled call gets no answer, but
the application finishes what it has started.

The server speaks version 2026-07-28 of the protocol, and 2025-11-25 and 2025-06-18 for
clients that begin with `initialize`.

## Protocol

Write one JSON object on one line, and read one line back:

```json
{"protocol":2,"window":1,"command":"click","args":{"element":"button \"Save\""}}
```

```json
{"ok":{"element":{"id":"e4"},"at":[43.55,22.0],"receives":{"id":"e4"}}}
```

`window` can be left out if there is only one. A failure has a stable `code`, a
`message`, and `matches` if several elements match:

```json
{"error":{"code":"ambiguous","message":"2 elements match button","matches":[]}}
```

A connection answers any number of requests, in order. The reply to `screenshot` has
`bytes`, and that many bytes of RGBA pixels follow its line. The commands and arguments
are those of `Command` in `crates/rxui-core/src/devtools/protocol.rs`. The protocol
is not stable yet, so use a command of the same version as the application.
