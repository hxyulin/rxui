# rxui-cli

The `rxui` command inspects, drives and measures a running
[RXUI](https://github.com/hxyulin/rxui) application, for scripts and coding agents.

```sh
cargo install rxui-cli
```

Build the application with the `devtools` feature of `rxui` and start it with
`RXUI_DEVTOOLS=1`. Then, from another shell:

```sh
rxui windows
rxui tree
rxui click button "Save"
rxui screenshot -o window.png
```

`rxui mcp` offers the same commands to a coding agent as a Model Context Protocol server
over standard input and output.

[The guide](https://github.com/hxyulin/rxui/blob/main/docs/devtools-cli.md) lists every
command and explains who can connect. macOS and Linux only.
