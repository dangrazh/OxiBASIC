'use strict';

const fs = require('fs');
const path = require('path');
const vscode = require('vscode');
const {
  LanguageClient,
  RevealOutputChannelOn,
  Trace
} = require('vscode-languageclient/node');

let client = null;
let outputChannel = null;

async function activate(context) {
  outputChannel = vscode.window.createOutputChannel('VB6 / VBA LSP');
  context.subscriptions.push(outputChannel);

  context.subscriptions.push(
    vscode.workspace.onDidChangeTextDocument((event) => {
      void maybeTriggerDotCompletion(event);
    })
  );

  context.subscriptions.push(
    vscode.commands.registerCommand('vb6Lsp.restartLanguageServer', async () => {
      await restartClient(context, true);
    })
  );

  context.subscriptions.push(
    vscode.workspace.onDidChangeConfiguration(async (event) => {
      if (event.affectsConfiguration('vb6Lsp')) {
        await restartClient(context, false);
      }
    })
  );

  await startClient(context, false);
}

async function deactivate() {
  if (client) {
    const activeClient = client;
    client = null;
    await activeClient.stop();
  }
}

async function restartClient(context, explicit) {
  if (client) {
    const activeClient = client;
    client = null;
    await activeClient.stop();
  }

  await startClient(context, explicit);
}

async function startClient(context, explicit) {
  const launch = resolveServerLaunch();
  if (!launch) {
    const message = [
      'Unable to locate `vba_lsp`.',
      'Set `vb6Lsp.server.path`, build the Rust server so `target/debug/vba_lsp(.exe)` exists,',
      'or enable `vb6Lsp.server.useCargoRun` while developing this repository.'
    ].join(' ');
    outputChannel.appendLine(message);
    if (explicit) {
      vscode.window.showErrorMessage(message);
    }
    return;
  }

  const serverOptions = {
    command: launch.command,
    args: launch.args,
    options: launch.options
  };

  const clientOptions = {
    documentSelector: [
      { scheme: 'file', language: 'vb6' },
      { scheme: 'untitled', language: 'vb6' }
    ],
    outputChannel,
    revealOutputChannelOn: RevealOutputChannelOn.Never,
    synchronize: {
      configurationSection: 'vb6Lsp'
    }
  };

  client = new LanguageClient(
    'vb6Lsp',
    'VB6 / VBA Language Server',
    serverOptions,
    clientOptions
  );
  client.setTrace(traceLevel());

  try {
    const disposable = client.start();
    context.subscriptions.push(disposable);
    await disposable;
    outputChannel.appendLine(`Started VB6 / VBA language server: ${launch.label}`);
    if (explicit) {
      vscode.window.showInformationMessage('VB6 / VBA language server restarted.');
    }
  } catch (error) {
    const message = `Failed to start VB6 / VBA language server: ${error && error.message ? error.message : String(error)}`;
    outputChannel.appendLine(message);
    vscode.window.showErrorMessage(message);
  }
}

function resolveServerLaunch() {
  const config = vscode.workspace.getConfiguration('vb6Lsp');
  const configuredPath = normalizeConfiguredPath(config.get('server.path', ''));
  const configuredArgs = normalizeArgs(config.get('server.args', []));
  const cwd = resolveWorkingDirectory(config.get('server.cwd', ''));

  if (configuredPath) {
    return {
      command: configuredPath,
      args: configuredArgs,
      options: cwd ? { cwd } : {},
      label: configuredPath
    };
  }

  if (config.get('server.useCargoRun', false)) {
    const workspaceRoot = firstWorkspaceFolder();
    if (workspaceRoot && fileExists(path.join(workspaceRoot, 'Cargo.toml'))) {
      return {
        command: 'cargo',
        args: ['run', '--quiet', '--bin', 'vba_lsp'].concat(configuredArgs),
        options: { cwd: cwd || workspaceRoot },
        label: 'cargo run --quiet --bin vba_lsp'
      };
    }
  }

  for (const candidate of candidateExecutablePaths()) {
    if (fileExists(candidate)) {
      return {
        command: candidate,
        args: configuredArgs,
        options: cwd ? { cwd } : {},
        label: candidate
      };
    }
  }

  const pathExecutable = executableFromPath();
  if (pathExecutable) {
    return {
      command: pathExecutable,
      args: configuredArgs,
      options: cwd ? { cwd } : {},
      label: pathExecutable
    };
  }

  return null;
}

function normalizeConfiguredPath(configuredPath) {
  if (!configuredPath || typeof configuredPath !== 'string') {
    return '';
  }

  if (path.isAbsolute(configuredPath)) {
    return configuredPath;
  }

  const workspaceRoot = firstWorkspaceFolder();
  return workspaceRoot ? path.resolve(workspaceRoot, configuredPath) : path.resolve(configuredPath);
}

function normalizeArgs(value) {
  if (!Array.isArray(value)) {
    return [];
  }

  return value.filter((item) => typeof item === 'string');
}

function resolveWorkingDirectory(configuredCwd) {
  if (configuredCwd && typeof configuredCwd === 'string') {
    if (path.isAbsolute(configuredCwd)) {
      return configuredCwd;
    }

    const workspaceRoot = firstWorkspaceFolder();
    return workspaceRoot ? path.resolve(workspaceRoot, configuredCwd) : path.resolve(configuredCwd);
  }

  return firstWorkspaceFolder();
}

function candidateExecutablePaths() {
  const workspaceRoot = firstWorkspaceFolder();
  if (!workspaceRoot) {
    return [];
  }

  const names = process.platform === 'win32'
    ? ['vba_lsp.exe', 'vba_lsp']
    : ['vba_lsp'];
  const roots = [
    path.join(workspaceRoot, 'target', 'debug'),
    path.join(workspaceRoot, 'target', 'release')
  ];

  const candidates = [];
  for (const root of roots) {
    for (const name of names) {
      candidates.push(path.join(root, name));
    }
  }

  return candidates;
}

function executableFromPath() {
  const pathValue = process.env.PATH || '';
  const segments = pathValue.split(path.delimiter).filter(Boolean);
  const names = process.platform === 'win32'
    ? ['vba_lsp.exe', 'vba_lsp']
    : ['vba_lsp'];

  for (const segment of segments) {
    for (const name of names) {
      const candidate = path.join(segment, name);
      if (fileExists(candidate)) {
        return candidate;
      }
    }
  }

  return '';
}

function firstWorkspaceFolder() {
  const folders = vscode.workspace.workspaceFolders || [];
  return folders.length > 0 ? folders[0].uri.fsPath : '';
}

function fileExists(candidate) {
  try {
    return fs.statSync(candidate).isFile();
  } catch (_) {
    return false;
  }
}

function traceLevel() {
  const value = vscode.workspace.getConfiguration('vb6Lsp').get('trace.server', 'off');
  switch (value) {
    case 'messages':
      return Trace.Messages;
    case 'verbose':
      return Trace.Verbose;
    default:
      return Trace.Off;
  }
}

async function maybeTriggerDotCompletion(event) {
  const editor = vscode.window.activeTextEditor;
  if (!editor || editor.document !== event.document || editor.document.languageId !== 'vb6') {
    return;
  }

  const typedDot = event.contentChanges.some((change) => isMemberAccessDotInsertion(editor.document, change));
  if (!typedDot) {
    return;
  }

  await vscode.commands.executeCommand('editor.action.triggerSuggest');
}

function isMemberAccessDotInsertion(document, change) {
  if (!change || change.rangeLength !== 0 || change.text !== '.') {
    return false;
  }

  const dotPosition = change.range.start.translate(0, 1);
  const line = document.lineAt(dotPosition.line).text;
  const dotIndex = dotPosition.character - 1;
  if (dotIndex < 0 || dotIndex >= line.length || line.charAt(dotIndex) !== '.') {
    return false;
  }

  const beforeDot = line.slice(0, dotIndex).trimEnd();
  if (!beforeDot) {
    return false;
  }

  const lastChar = beforeDot.charAt(beforeDot.length - 1);
  return /[A-Za-z0-9_\)\]]/.test(lastChar);
}

module.exports = {
  activate,
  deactivate
};
