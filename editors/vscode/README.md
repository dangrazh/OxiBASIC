# VB6 / VBA VS Code Client

This folder contains a VS Code extension that launches the `vba_lsp` server from this repository.

## Current Scope

The extension is a thin LSP client. It currently provides whatever the Rust server exposes:

- diagnostics
- document symbols
- hover
- go to definition
- VB6/VBA syntax highlighting

It is intentionally separate from syntax highlighting or debugger work.

## Installation During Development

1. Build the language server in this repository:

   ```powershell
   cargo build --bin vba_lsp
   ```

2. In this folder, install the extension dependency:

   ```powershell
   npm install
   ```

3. Open this folder in VS Code and press `F5` to launch an Extension Development Host.

## Working With `.vbp` Projects

The language server is currently strongest when you open the repository or project root as the
workspace, rather than opening isolated files ad hoc.

Recommended setup for code that belongs to a VB6 project:

1. Open the directory that contains the `.vbp` file as your VS Code workspace.
2. Keep `vb6Lsp.server.cwd` empty unless you have a good reason to override it.
   The extension will then use the first workspace folder as the server working directory.
3. If the language server binary lives outside the project root, set `vb6Lsp.server.path`
   explicitly.

Current server limitation:

- the LSP server is still document-oriented, not fully `.vbp`-merged for cross-file symbol and
  diagnostic context

Practical implication:

- opening the project root is still the right habit because it gives the extension stable path and
  startup behavior now, and it lines up with the next server milestone when `.vbp`-aware merged
  analysis lands

## Settings

- `vb6Lsp.server.path`
  Path to a `vba_lsp` executable.

- `vb6Lsp.server.args`
  Extra arguments passed to the server.

- `vb6Lsp.server.cwd`
  Optional working directory for the server process.

- `vb6Lsp.server.useCargoRun`
  Launches `cargo run --quiet --bin vba_lsp` instead of a compiled executable.
  This is convenient while developing this repository, but not appropriate for normal editor use.

- `vb6Lsp.trace.server`
  VS Code language-client trace level: `off`, `messages`, or `verbose`.

## Server Discovery

If `vb6Lsp.server.path` is empty, the extension looks for the server in this order:

1. `target/debug/vba_lsp(.exe)` under the first workspace folder
2. `target/release/vba_lsp(.exe)` under the first workspace folder
3. `vba_lsp(.exe)` on `PATH`

If `vb6Lsp.server.useCargoRun` is enabled, it will instead try:

```powershell
cargo run --quiet --bin vba_lsp
```

from the first workspace folder, provided that folder contains `Cargo.toml`.

For repo-local development, this means:

- open `C:\codex\vba` as the workspace
- enable `vb6Lsp.server.useCargoRun`

For ordinary use against a built server, prefer:

- build `vba_lsp`
- set `vb6Lsp.server.path` to the compiled executable
- open the VB6 project folder that contains the `.vbp`

## Packaging

After `npm install`, package the extension with your preferred VS Code packaging flow, for example:

```powershell
npx @vscode/vsce package
```

The repo also contains a release script that rebuilds the Rust server and packages the VS Code
extension in one step:

```powershell
pwsh -File scripts\release-vscode.ps1
```
