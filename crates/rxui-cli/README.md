# rxui-cli

The `rxui` command applies edits to a running [RXUI](https://github.com/hxyulin/rxui)
application, and inspects, drives and measures one for scripts and coding agents.

```sh
cargo install rxui-cli
```

## Developing

```sh
rxui dev
```

This builds the application in the current directory, runs it, and applies your edits when
you save. Windows stay open and entities keep their values. An edit that cannot apply
leads to a restart, with the reason. It works on macOS on Apple silicon, and on x86-64
Linux with glibc.
[Hot reload](https://github.com/hxyulin/rxui/blob/main/docs/hot-reload.md) lists what
each kind of edit does.

## Inspecting and driving

Build the application with the `devtools` feature of `rxui` and start it with
`RXUI_DEVTOOLS=1`. Then, from another shell:

```sh
rxui windows
rxui tree
rxui click button "Save"
rxui why label "3.7 V"
rxui screenshot -o window.png
```

`rxui mcp` offers the same commands to a coding agent as a Model Context Protocol server
over standard input and output.

[The guide](https://github.com/hxyulin/rxui/blob/main/docs/devtools-cli.md) lists every
command and explains who can connect. These commands work on macOS and Linux.

`rxui dev` follows the approach of the Dioxus CLI. [Its license](THIRD-PARTY.md) is
included.
