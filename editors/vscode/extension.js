// The Mentaculus extension's activation half: the language-server client
// (ADR-0099). The server binary is not downloaded — the developer builds it
// (`cargo build`) and points `mentaculus.serverPath` at it, or leaves the
// default (`mentaculus-ls` found on PATH). The grammar half stays
// declarative (ADR-0042); this file only starts and stops the client.

const vscode = require('vscode');
const { LanguageClient, TransportKind } = require('vscode-languageclient/node');

let client;

function activate(context) {
  const serverPath =
    vscode.workspace.getConfiguration('mentaculus').get('serverPath') ||
    'mentaculus-ls';
  const serverOptions = {
    command: serverPath,
    transport: TransportKind.stdio,
  };
  const clientOptions = {
    documentSelector: [{ language: 'mentaculus', scheme: 'file' }],
    // Disk changes outside the editor (branch switches, pulls) refresh the
    // server's index; editor-owned buffers stay authoritative until close.
    synchronize: {
      fileEvents: vscode.workspace.createFileSystemWatcher('**/*.mnt'),
    },
  };
  client = new LanguageClient('mentaculus', 'Mentaculus', serverOptions, clientOptions);
  context.subscriptions.push(client.start());
}

function deactivate() {
  if (client) {
    return client.stop();
  }
  return undefined;
}

module.exports = { activate, deactivate };
