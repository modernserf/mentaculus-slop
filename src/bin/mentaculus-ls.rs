//! `mentaculus-ls` — the Mentaculus language server (ADR-0099): a stdio LSP
//! over the engine's own front end, serving tier 1 — file-resident
//! definitions — plus its two riders, hover (an entry's `db.doc` rendered
//! as markdown) and publish-diagnostics (parse errors plus the lint pass,
//! tier 2 of ADR-0099 per ADR-0238). The
//! index is `mentaculus_slop::index`; this binary owns only the protocol:
//! full-text sync, the byte-offset → UTF-16 position mapping (one
//! conversion point, astral-correct), and the file:// URI codec. No
//! TypeScript reimplementation of parsing or resolution exists — the front
//! end is the front end, and a second parser would be drift by construction.
//!
//! Native-only: the WASM core is the browser binding and the LSP is the
//! editor binding; the two never share a build (the lsp-server dependency
//! is target-gated out of the wasm build).

#[cfg(target_arch = "wasm32")]
fn main() {
    eprintln!("mentaculus-ls is a native-only tool (ADR-0099)");
    std::process::exit(2);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::io::Result<()> {
    let (connection, io_threads) = lsp_server::Connection::stdio();
    let result = native::run(connection);
    if let Err(e) = &result {
        eprintln!("mentaculus-ls: {e}");
    }
    let _ = io_threads.join();
    result
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use lsp_server::{Connection, ErrorCode, Message, Notification, RequestId, Response};
    use mentaculus_slop::index::{self, FileIndex};
    use mentaculus_slop::lint;
    use serde::{Deserialize, Serialize};
    use serde_json::{Value, json};
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    // ── the one position-mapping point (ADR-0099) ──────────────────────
    // Source conventions are byte offsets (language.md); LSP positions are
    // UTF-16 line/character. Every conversion in the server goes through
    // [`LineIndex`], which is UTF-16-correct over astral characters in
    // string literals.

    /// UTF-16 code-unit line/character position (the LSP wire shape).
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Position {
        pub line: u32,
        pub character: u32,
    }

    struct LineIndex {
        /// Byte offset of each line's start; index == line number.
        line_starts: Vec<usize>,
    }

    impl LineIndex {
        fn new(text: &str) -> Self {
            let mut line_starts = vec![0];
            for (i, b) in text.bytes().enumerate() {
                if b == b'\n' {
                    line_starts.push(i + 1);
                }
            }
            LineIndex { line_starts }
        }

        fn line_of(&self, offset: usize) -> usize {
            self.line_starts
                .partition_point(|&start| start <= offset)
                .saturating_sub(1)
        }

        /// LSP position → byte offset. The position is clamped to the
        /// text's shape (past-EOF lines and columns land on the nearest
        /// legal boundary); a column landing inside a surrogate pair clamps
        /// to the pair's start — VSCode does the same.
        fn offset(&self, text: &str, pos: Position) -> usize {
            let line = (pos.line as usize).min(self.line_starts.len() - 1);
            let start = self.line_starts[line];
            let end = self
                .line_starts
                .get(line + 1)
                .copied()
                .unwrap_or(text.len());
            let line_text = text[start..end]
                .strip_suffix('\n')
                .unwrap_or(&text[start..end]);
            let mut units = 0u32;
            let mut bytes = 0usize;
            for ch in line_text.chars() {
                if units + ch.len_utf16() as u32 > pos.character {
                    break;
                }
                units += ch.len_utf16() as u32;
                bytes += ch.len_utf8();
            }
            start + bytes
        }

        /// Byte offset → LSP position (UTF-16 character column). A
        /// non-boundary offset snaps left to the containing char's start —
        /// defensive, since well-behaved clients only send boundary
        /// offsets.
        fn position(&self, text: &str, offset: usize) -> Position {
            let mut offset = offset.min(text.len());
            while offset > 0 && !text.is_char_boundary(offset) {
                offset -= 1;
            }
            let line = self.line_of(offset);
            let start = self.line_starts[line];
            let character: u32 = text[start..offset]
                .chars()
                .map(|ch| ch.len_utf16() as u32)
                .sum();
            Position {
                line: line as u32,
                character,
            }
        }
    }

    // ── the file:// URI codec ───────────────────────────────────────────

    /// Percent-decode a URI path component. Invalid escapes pass through.
    fn percent_decode(s: &str) -> String {
        let bytes = s.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' && i + 2 < bytes.len() {
                if let Ok(b) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                    out.push(b);
                    i += 3;
                    continue;
                }
            }
            out.push(bytes[i]);
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    /// `file://` URI → filesystem path. Only `file` URIs are local; a
    /// non-local authority (a remote host) yields None.
    fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
        let rest = uri.strip_prefix("file://")?;
        let path = rest.strip_prefix("localhost").unwrap_or(rest);
        Some(PathBuf::from(percent_decode(path)))
    }

    /// Filesystem path → `file://` URI. The path is percent-encoded
    /// conservatively: RFC 3986 unreserved characters plus `/` and `:` (a
    /// path may contain a colon) pass raw; everything else escapes.
    fn path_to_file_uri(path: &Path) -> String {
        let mut out = String::from("file://");
        for ch in path.to_string_lossy().chars() {
            match ch {
                'A'..='Z' | 'a'..='z' | '0'..='9' | '-' | '_' | '.' | '~' | '/' | ':' => {
                    out.push(ch)
                }
                _ => {
                    let mut buf = [0u8; 4];
                    for b in ch.encode_utf8(&mut buf).as_bytes() {
                        out.push_str(&format!("%{b:02X}"));
                    }
                }
            }
        }
        out
    }

    // ── protocol shapes (the typed subset this server speaks) ──────────

    #[derive(Deserialize)]
    struct TextDocument {
        uri: String,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct TextDocumentPositionParams {
        text_document: TextDocument,
        position: Position,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct DidOpenTextDocument {
        uri: String,
        text: String,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct DidOpenParams {
        text_document: DidOpenTextDocument,
    }

    #[derive(Deserialize)]
    struct ContentChange {
        text: String,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct DidChangeParams {
        text_document: TextDocument,
        content_changes: Vec<ContentChange>,
    }

    #[derive(Deserialize)]
    struct DidCloseParams {
        text_document: TextDocument,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct FileEvent {
        uri: String,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct DidChangeWatchedFilesParams {
        changes: Vec<FileEvent>,
    }

    // ── workspace state ─────────────────────────────────────────────────

    struct FileState {
        uri: String,
        text: String,
        line_index: LineIndex,
        index: FileIndex,
        /// The editor owns this buffer (`didOpen` without `didClose`): disk
        /// events for it are ignored until close — the unsaved buffer is
        /// the truth the client sees, and `didChange` refreshes it.
        open_in_editor: bool,
    }

    struct Workspace {
        /// The single workspace root the server scanned (None when the
        /// client supplied none); kept for the ignored-path check so
        /// generated copies stay out of the index after startup.
        root: Option<PathBuf>,
        /// Sorted by path, so "first head of this name" is a deterministic
        /// scan order — the resolution approximation's tie-break.
        files: BTreeMap<PathBuf, FileState>,
    }

    impl Workspace {
        fn scan(root: &Path) -> Self {
            let mut files = BTreeMap::new();
            for (path, src, index) in index::scan_workspace(root) {
                let uri = path_to_file_uri(&path);
                let line_index = LineIndex::new(&src);
                files.insert(
                    path,
                    FileState {
                        uri,
                        text: src,
                        line_index,
                        index,
                        open_in_editor: false,
                    },
                );
            }
            Workspace {
                root: Some(root.to_path_buf()),
                files,
            }
        }

        /// Whether `path` lies under a directory the workspace index
        /// excludes (build outputs such as `dist/`, VCS/tool metadata).
        fn ignores(&self, path: &Path) -> bool {
            self.root
                .as_deref()
                .is_some_and(|root| index::is_ignored_path(root, path))
        }

        /// Read one file from disk into the index (the watched-files and
        /// didClose path). Missing/unreadable files are dropped; ignored
        /// paths never enter the index.
        fn reload(&mut self, path: &Path) {
            if self.ignores(path) {
                self.files.remove(path);
                return;
            }
            match std::fs::read_to_string(path) {
                Ok(src) => {
                    let uri = self
                        .files
                        .get(path)
                        .map(|f| f.uri.clone())
                        .unwrap_or_else(|| path_to_file_uri(path));
                    let open_in_editor = self
                        .files
                        .get(path)
                        .map(|f| f.open_in_editor)
                        .unwrap_or(false);
                    let line_index = LineIndex::new(&src);
                    let index = index::index_file(&src);
                    self.files.insert(
                        path.to_path_buf(),
                        FileState {
                            uri,
                            text: src,
                            line_index,
                            index,
                            open_in_editor,
                        },
                    );
                }
                Err(_) => {
                    self.files.remove(path);
                }
            }
        }

        /// First head named `name` in scan order, with its file.
        fn head_anywhere(&self, name: &str) -> Option<(&FileState, &index::Head)> {
            for file in self.files.values() {
                if let Some(head) = file.index.head(name) {
                    return Some((file, head));
                }
            }
            None
        }

        /// Publish one file's diagnostics: parse errors plus the lint pass
        /// over the engine's own front end (tier 2, ADR-0099/ADR-0238). Files
        /// with no entry (never scanned/opened) are published empty to clear.
        fn publish(&self, connection: &Connection, path: &Path) {
            let Some(file) = self.files.get(path) else {
                return;
            };
            let diagnostics: Vec<Value> = lint::lint_file(path, &file.text)
                .into_iter()
                .map(|d| {
                    json!({
                        "range": {
                            "start": file.line_index.position(&file.text, d.span.start),
                            "end": file.line_index.position(&file.text, d.span.end.max(d.span.start)),
                        },
                        "severity": d.severity.lsp_code(),
                        "code": d.rule,
                        "message": d.message,
                        "source": "mentaculus",
                    })
                })
                .collect();
            let note = Notification::new(
                "textDocument/publishDiagnostics".to_string(),
                json!({ "uri": file.uri, "diagnostics": diagnostics }),
            );
            let _ = connection.sender.send(Message::Notification(note));
        }

        /// Publish empty diagnostics for a file that left the index
        /// (deleted from disk) — the editor's Problems panel clears.
        fn publish_cleared(&self, connection: &Connection, uri: &str) {
            let note = Notification::new(
                "textDocument/publishDiagnostics".to_string(),
                json!({ "uri": uri, "diagnostics": [] }),
            );
            let _ = connection.sender.send(Message::Notification(note));
        }

        fn publish_all(&self, connection: &Connection) {
            for path in self.files.keys() {
                self.publish(connection, path);
            }
        }

        // ── requests ────────────────────────────────────────────────────

        /// `textDocument/definition`: the occurrence at the position (one
        /// byte back, so a caret sitting just past an identifier's last
        /// character still resolves) resolves to the first head of the same
        /// name in scan order. For a builtin predicate that first head is
        /// its glossary documentation entry — the `db.schema(predicate.builtin())`
        /// entry whose head is the builtin's own name (ADR-0099 as amended
        /// 2026-12-08); a reserved name with no workspace entry still
        /// resolves to nothing.
        fn definition(&self, params: &Value) -> Result<Option<Value>, String> {
            let params: TextDocumentPositionParams =
                serde_json::from_value(params.clone()).map_err(|e| e.to_string())?;
            let path = file_uri_to_path(&params.text_document.uri)
                .ok_or_else(|| format!("not a file URI: {}", params.text_document.uri))?;
            let Some(file) = self.files.get(&path) else {
                return Ok(None);
            };
            let mut offset = file.line_index.offset(&file.text, params.position);
            if file.index.occurrence_at(offset).is_none() {
                offset = offset.saturating_sub(1);
            }
            let Some(occ) = file.index.occurrence_at(offset) else {
                return Ok(None);
            };
            match self.head_anywhere(&occ.name) {
                Some((target, head)) => {
                    let start = target.line_index.position(&target.text, head.span.start);
                    let end = target.line_index.position(&target.text, head.span.end);
                    Ok(Some(
                        json!({ "uri": target.uri, "range": { "start": start, "end": end } }),
                    ))
                }
                None => Ok(None),
            }
        }

        /// `textDocument/hover`: the occurrence's entry doc rendered as
        /// markdown — docs are data, so this is a read, not a resolution;
        /// it works for reserved names' documenting entries too. An
        /// occurrence that is neither documented nor reserved hovers
        /// nothing (plain variables, mostly).
        fn hover(&self, params: &Value) -> Result<Option<Value>, String> {
            let params: TextDocumentPositionParams =
                serde_json::from_value(params.clone()).map_err(|e| e.to_string())?;
            let path = file_uri_to_path(&params.text_document.uri)
                .ok_or_else(|| format!("not a file URI: {}", params.text_document.uri))?;
            let Some(file) = self.files.get(&path) else {
                return Ok(None);
            };
            let mut offset = file.line_index.offset(&file.text, params.position);
            if file.index.occurrence_at(offset).is_none() {
                offset = offset.saturating_sub(1);
            }
            let Some(occ) = file.index.occurrence_at(offset) else {
                return Ok(None);
            };
            let range = {
                let start = file.line_index.position(&file.text, occ.span.start);
                let end = file.line_index.position(&file.text, occ.span.end);
                json!({ "start": start, "end": end })
            };
            let value = match self.head_anywhere(&occ.name) {
                Some((_target, head)) => {
                    let doc = head
                        .doc
                        .as_ref()
                        .map(|d| index::render_doc_markdown(d))
                        .unwrap_or_else(|| "no `db.doc` on this entry".to_string());
                    format!("**`{}`**\n\n{}", occ.name, doc)
                }
                None if index::is_reserved(&occ.name) => format!(
                    "**`{}`**\n\nReserved vocabulary — a builtin with no source in the workspace.",
                    occ.name
                ),
                None => return Ok(None),
            };
            Ok(Some(
                json!({ "contents": { "kind": "markdown", "value": value }, "range": range }),
            ))
        }

        // ── notifications ───────────────────────────────────────────────

        fn did_open(&mut self, params: &Value, connection: &Connection) {
            let Ok(params) = serde_json::from_value::<DidOpenParams>(params.clone()) else {
                return;
            };
            let Some(path) = file_uri_to_path(&params.text_document.uri) else {
                return;
            };
            if self.ignores(&path) {
                return;
            }
            let uri = params.text_document.uri.clone();
            let text = params.text_document.text;
            let line_index = LineIndex::new(&text);
            let index = index::index_file(&text);
            self.files.insert(
                path.clone(),
                FileState {
                    uri,
                    text,
                    line_index,
                    index,
                    open_in_editor: true,
                },
            );
            self.publish(connection, &path);
        }

        /// Full-text sync: the last change's text replaces the buffer (the
        /// full-sync contract is that every change carries the whole text).
        fn did_change(&mut self, params: &Value, connection: &Connection) {
            let Ok(params) = serde_json::from_value::<DidChangeParams>(params.clone()) else {
                return;
            };
            let Some(path) = file_uri_to_path(&params.text_document.uri) else {
                return;
            };
            let Some(text) = params.content_changes.last().map(|c| c.text.clone()) else {
                return;
            };
            if let Some(file) = self.files.get_mut(&path) {
                file.line_index = LineIndex::new(&text);
                file.text = text;
                file.index = index::index_file(&file.text);
            }
            self.publish(connection, &path);
        }

        /// Close reverts to disk: the unsaved buffer is gone, and the
        /// disk's content is what the index should carry again.
        fn did_close(&mut self, params: &Value, connection: &Connection) {
            let Ok(params) = serde_json::from_value::<DidCloseParams>(params.clone()) else {
                return;
            };
            let Some(path) = file_uri_to_path(&params.text_document.uri) else {
                return;
            };
            let old_uri = self.files.get(&path).map(|f| f.uri.clone());
            self.reload(&path);
            if self.files.contains_key(&path) {
                self.publish(connection, &path);
            } else if let Some(uri) = old_uri {
                // the file vanished while open (closed after a delete)
                self.publish_cleared(connection, &uri);
            }
        }

        /// Disk changes for files the editor does not own (branch switches,
        /// pulls): re-read and re-index. Editor-owned files are skipped —
        /// their buffer is the truth until close.
        fn watched(&mut self, params: &Value, connection: &Connection) {
            let Ok(params) = serde_json::from_value::<DidChangeWatchedFilesParams>(params.clone())
            else {
                return;
            };
            for change in &params.changes {
                let Some(path) = file_uri_to_path(&change.uri) else {
                    continue;
                };
                if self.ignores(&path) {
                    continue;
                }
                let owned = self.files.get(&path).map(|f| f.open_in_editor);
                if owned == Some(true) {
                    continue;
                }
                let old_uri = self.files.get(&path).map(|f| f.uri.clone());
                self.reload(&path);
                match self.files.get(&path) {
                    Some(_) => self.publish(connection, &path),
                    // the file left the workspace (deleted, unreadable):
                    // clear whatever diagnostics the editor still holds
                    None => {
                        if let Some(uri) = old_uri {
                            self.publish_cleared(connection, &uri);
                        }
                    }
                }
            }
        }
    }

    // ── the server loop ─────────────────────────────────────────────────

    fn server_capabilities() -> Value {
        json!({
            "textDocumentSync": { "openClose": true, "change": 1 },
            "definitionProvider": true,
            "hoverProvider": true,
        })
    }

    /// The workspace root from initialize params: `rootUri`, then
    /// `workspaceFolders[0]`, then the deprecated `rootPath`. One workspace
    /// root (ADR-0099's protocol shape); none → an empty workspace the
    /// didOpen path still populates.
    fn workspace_root(params: &Value) -> Option<PathBuf> {
        if let Some(uri) = params.get("rootUri").and_then(|v| v.as_str()) {
            if let Some(path) = file_uri_to_path(uri) {
                return Some(path);
            }
        }
        if let Some(folders) = params.get("workspaceFolders").and_then(|v| v.as_array()) {
            for folder in folders {
                if let Some(uri) = folder.get("uri").and_then(|v| v.as_str()) {
                    if let Some(path) = file_uri_to_path(uri) {
                        return Some(path);
                    }
                }
            }
        }
        params
            .get("rootPath")
            .and_then(|v| v.as_str())
            .map(PathBuf::from)
    }

    fn respond(connection: &Connection, id: RequestId, result: Result<Option<Value>, String>) {
        let response = match result {
            Ok(value) => Response::new_ok(id, value),
            Err(message) => Response::new_err(
                id,
                ErrorCode::InternalError as i32,
                format!("mentaculus-ls: {message}"),
            ),
        };
        let _ = connection.sender.send(Message::Response(response));
    }

    pub fn run(connection: Connection) -> std::io::Result<()> {
        let init = connection
            .initialize(server_capabilities())
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        let mut ws = match workspace_root(&init) {
            Some(root) => Workspace::scan(&root),
            None => Workspace {
                root: None,
                files: BTreeMap::new(),
            },
        };
        ws.publish_all(&connection);
        for msg in connection.receiver.iter() {
            match msg {
                Message::Request(req) => {
                    if connection
                        .handle_shutdown(&req)
                        .map_err(|e| std::io::Error::other(format!("shutdown: {e}")))?
                    {
                        break;
                    }
                    let id = req.id.clone();
                    match req.method.as_str() {
                        "textDocument/definition" => {
                            respond(&connection, id, ws.definition(&req.params))
                        }
                        "textDocument/hover" => respond(&connection, id, ws.hover(&req.params)),
                        other => {
                            let response = Response::new_err(
                                id,
                                ErrorCode::MethodNotFound as i32,
                                format!("mentaculus-ls: unhandled method {other:?}"),
                            );
                            let _ = connection.sender.send(Message::Response(response));
                        }
                    }
                }
                Message::Notification(not) => match not.method.as_str() {
                    "textDocument/didOpen" => ws.did_open(&not.params, &connection),
                    "textDocument/didChange" => ws.did_change(&not.params, &connection),
                    "textDocument/didClose" => ws.did_close(&not.params, &connection),
                    "workspace/didChangeWatchedFiles" => ws.watched(&not.params, &connection),
                    "exit" => break,
                    _ => {}
                },
                Message::Response(_) => {}
            }
        }
        Ok(())
    }

    // ── tests ───────────────────────────────────────────────────────────

    #[cfg(test)]
    mod tests {
        use super::*;
        use lsp_server::{Connection, Request};

        #[test]
        fn uri_round_trip() {
            for path in [
                "/plain/path.mnt",
                "/with space/and.dots.mnt",
                "/über/ünïcode/файл.mnt",
                "/emoji-🛸/doc.mnt",
                "/percent-100%/weird~tilde.mnt",
            ] {
                let uri = path_to_file_uri(Path::new(path));
                assert!(uri.starts_with("file://"));
                assert_eq!(
                    file_uri_to_path(&uri).unwrap(),
                    PathBuf::from(path),
                    "round trip failed for {path} via {uri}"
                );
            }
            // a percent escape in the path decodes, and non-file schemes
            // (an unsaved buffer, a remote authority) are not files
            assert_eq!(
                file_uri_to_path("file:///a%20space/b.mnt").unwrap(),
                PathBuf::from("/a space/b.mnt")
            );
            assert!(file_uri_to_path("untitled:Untitled-1").is_none());
            assert!(file_uri_to_path("https://host/x.mnt").is_none());
        }

        #[test]
        fn positions_are_utf16_correct_over_astral_characters() {
            // 𝕏 (U+1D54F) is 4 UTF-8 bytes but 2 UTF-16 units; é is 2 bytes,
            // 1 unit — the astral char rides inside a string literal, the
            // case ADR-0099 calls out. Line 0 is `a(db.doc("𝕏 é done"))`;
            // columns: `a(` 0-1, `db.doc` 2-7, `(` 8, `"` 9, 𝕏 10-11 (bytes
            // 10-13), space 12, é 13 (bytes 15-16), space 14.
            let src = "a(db.doc(\"𝕏 é done\"))\nb(1)\n";
            let li = LineIndex::new(src);
            let quote = src.find('"').unwrap();
            let x_start = quote + 1;

            // the astral char's byte length and its column count disagree
            // by exactly the surrogate pair: end of 𝕏 is byte x_start+4 but
            // column 12; é ends at byte x_start+7, column 14
            let p = li.position(src, x_start + 4);
            assert_eq!(
                p,
                Position {
                    line: 0,
                    character: 12
                }
            );
            let p = li.position(src, x_start + 7);
            assert_eq!(
                p,
                Position {
                    line: 0,
                    character: 14
                }
            );
            // and the mapping comes back: column 12 is the byte past 𝕏;
            // column 13 is é's own start (its one unit fills that column)
            let off = li.offset(
                src,
                Position {
                    line: 0,
                    character: 12,
                },
            );
            assert_eq!(off, x_start + 4);
            let off = li.offset(
                src,
                Position {
                    line: 0,
                    character: 13,
                },
            );
            assert_eq!(off, x_start + 5);
            let off = li.offset(
                src,
                Position {
                    line: 0,
                    character: 14,
                },
            );
            assert_eq!(off, x_start + 7);
            // a non-boundary byte offset snaps left to the char's start
            let p = li.position(src, x_start + 6);
            assert_eq!(
                p,
                Position {
                    line: 0,
                    character: 13
                }
            );

            // plain ASCII lines map 1:1 after the multi-byte line above them
            let p = li.position(src, src.len());
            assert_eq!(
                p,
                Position {
                    line: 2,
                    character: 0
                }
            );
            let off = li.offset(
                src,
                Position {
                    line: 1,
                    character: 2,
                },
            );
            assert_eq!(&src[off..off + 1], "1");

            // clamping: past-EOF lines land on the text end, columns inside
            // a surrogate pair clamp to its start, and a column past the
            // line end lands on the newline (the line's true end)
            let off = li.offset(
                src,
                Position {
                    line: 9,
                    character: 0,
                },
            );
            assert_eq!(off, src.len());
            let off = li.offset(
                src,
                Position {
                    line: 0,
                    character: 1,
                },
            );
            assert_eq!(&src[off..off + 1], "(");
            let off = li.offset(
                src,
                Position {
                    line: 0,
                    character: 100,
                },
            );
            assert_eq!(off, src.find('\n').unwrap());
        }

        #[test]
        fn workspace_scan_excludes_generated_dist_copies() {
            let dir = std::env::temp_dir().join(format!("mnt-ls-dist-{}", std::process::id()));
            for sub in ["mnt/stdlib", "dist/mnt/stdlib"] {
                std::fs::create_dir_all(dir.join(sub)).unwrap();
            }
            std::fs::write(
                dir.join("mnt/stdlib/core.mnt"),
                "list.collect(db.doc(\"real source\"))\n",
            )
            .unwrap();
            // the generated copy sorts before mnt/ and carries the same
            // head — it must not become the definition target
            std::fs::write(
                dir.join("dist/mnt/stdlib/core.mnt"),
                "list.collect(db.doc(\"generated copy\"))\n",
            )
            .unwrap();
            let call_src = "scratch.caller(\n    db.doc(\"calls it\")\n    test()::\n        list.collect(1)\n    end\n)\n";
            std::fs::write(dir.join("call.mnt"), call_src).unwrap();

            let mut ws = Workspace::scan(&dir);
            assert!(ws.files.keys().all(|p| !p.starts_with(dir.join("dist"))));
            let dist_file = dir.join("dist/mnt/stdlib/core.mnt");
            ws.reload(&dist_file);
            assert!(ws.files.keys().all(|p| !p.starts_with(dir.join("dist"))));

            let call_uri = path_to_file_uri(&dir.join("call.mnt"));
            let offset = call_src.find("list.collect").unwrap() + 4;
            let pos = LineIndex::new(call_src).position(call_src, offset);
            let def = ws
                .definition(&json!({
                    "textDocument": { "uri": call_uri },
                    "position": pos,
                }))
                .unwrap()
                .unwrap();
            assert_eq!(
                def["uri"].as_str().unwrap(),
                path_to_file_uri(&dir.join("mnt/stdlib/core.mnt"))
            );
            std::fs::remove_dir_all(&dir).unwrap();
        }

        /// The acceptance shape of slice 3, exercised over an in-memory
        /// connection: initialize scans the workspace, a didOpen re-indexes,
        /// definition jumps a call site to its entry head in another file,
        /// hover renders that head's db.doc, parse errors publish as
        /// diagnostics, and a builtin call resolves to its glossary
        /// documentation entry.
        #[test]
        fn end_to_end_over_a_memory_connection() {
            let dir = std::env::temp_dir().join(format!("mnt-ls-e2e-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let head_src = "example.double(db.doc(\"Doubles its input.\"))\n";
            // the call site rides a test attr — a top-level call box would
            // itself be an entry head (every top-level box is an entry in
            // DB notation), which would shadow head.mnt's entry in scan
            // order
            let call_src = "scratch.caller(\n    db.doc(\"calls it\")\n    test()::\n        example.double(21)\n    end\n)\n\nlist.collect(out, [1, 2])\n";
            // the builtin's glossary-style documentation entry: the head is
            // the builtin's own name, the db.schema(predicate.builtin())
            // marker the stdlib carries — a builtin call resolves to this
            // entry (ADR-0099 as amended 2026-12-08)
            let builtin_src = "list.collect(\n    db.doc(\"Collects solutions into a list.\")\n    db.schema(predicate.builtin())\n)\n";
            // the broken file is its own unit: a file that fails to parse
            // contributes its errors and nothing else — its neighbors'
            // entries are untouched (ADR-0099's error posture)
            let err_src = "broken(::\n";
            std::fs::write(dir.join("builtin.mnt"), builtin_src).unwrap();
            std::fs::write(dir.join("head.mnt"), head_src).unwrap();
            std::fs::write(dir.join("call.mnt"), call_src).unwrap();
            std::fs::write(dir.join("err.mnt"), err_src).unwrap();

            let (client, server) = Connection::memory();
            let handle = std::thread::spawn(move || run(server).unwrap());

            let send = |msg: Message| client.sender.send(msg).unwrap();
            let recv = || -> Message { client.receiver.recv().unwrap() };

            // initialize + the scan's diagnostic publications (four files)
            send(Message::Request(Request::new(
                1.into(),
                "initialize".to_string(),
                json!({ "rootUri": path_to_file_uri(&dir) }),
            )));
            let mut got = Vec::new();
            for _ in 0..1 {
                got.push(recv());
            }
            let init_resp = got
                .iter()
                .find_map(|m| match m {
                    Message::Response(r) if r.id == 1.into() => Some(r),
                    _ => None,
                })
                .expect("initialize response");
            assert!(init_resp.response_result.is_ok());
            // the scan publications only flow after the `initialized`
            // notification (initialize_finish blocks on it)
            send(Message::Notification(Notification::new(
                "initialized".to_string(),
                json!({}),
            )));
            let mut got = Vec::new();
            for _ in 0..4 {
                got.push(recv());
            }
            // one publication per scanned file
            let diags: Vec<&str> = got
                .iter()
                .filter_map(|m| match m {
                    Message::Notification(n) if n.method == "textDocument/publishDiagnostics" => n
                        .params
                        .get("uri")
                        .and_then(|u| u.as_str())
                        .map(|u| u.rsplit('/').next().unwrap()),
                    _ => None,
                })
                .collect();
            assert_eq!(
                diags.len(),
                4,
                "one publication per scanned file: {diags:?}"
            );
            // err.mnt carries the parse errors; the clean files publish empty
            let err_pub = got
                .iter()
                .find_map(|m| match m {
                    Message::Notification(n)
                        if n.method == "textDocument/publishDiagnostics"
                            && n.params
                                .get("uri")
                                .and_then(|u| u.as_str())
                                .unwrap()
                                .ends_with("err.mnt") =>
                    {
                        Some(n)
                    }
                    _ => None,
                })
                .unwrap();
            let err_diags = err_pub.params["diagnostics"].as_array().unwrap();
            assert!(!err_diags.is_empty());
            assert_eq!(err_diags[0]["source"], "mentaculus");
            assert_eq!(err_diags[0]["severity"], 1);
            assert!(!err_diags[0]["message"].as_str().unwrap().is_empty());

            // didOpen call.mnt: definition from the call site resolves into
            // head.mnt; a builtin call resolves to its glossary documentation
            // entry in builtin.mnt; a reserved name with no workspace entry
            // (db.doc here) resolves to nothing
            let call_uri = path_to_file_uri(&dir.join("call.mnt"));
            send(Message::Notification(Notification::new(
                "textDocument/didOpen".to_string(),
                json!({
                    "textDocument": {
                        "uri": call_uri,
                        "languageId": "mentaculus",
                        "version": 1,
                        "text": call_src,
                    }
                }),
            )));
            recv(); // the didOpen publication

            let call_offset = call_src.find("example.double(21)").unwrap();
            let def_pos = LineIndex::new(call_src).position(call_src, call_offset + 4);
            send(Message::Request(Request::new(
                2.into(),
                "textDocument/definition".to_string(),
                json!({
                    "textDocument": { "uri": call_uri },
                    "position": def_pos,
                }),
            )));
            // the builtin call site: jumps to the documenting entry
            let builtin_pos = LineIndex::new(call_src)
                .position(call_src, call_src.find("list.collect").unwrap() + 4);
            send(Message::Request(Request::new(
                3.into(),
                "textDocument/definition".to_string(),
                json!({
                    "textDocument": { "uri": call_uri },
                    "position": builtin_pos,
                }),
            )));
            // a reserved name with no entry in this workspace: nothing
            let dbdoc_pos =
                LineIndex::new(call_src).position(call_src, call_src.find("db.doc").unwrap() + 2);
            send(Message::Request(Request::new(
                4.into(),
                "textDocument/definition".to_string(),
                json!({
                    "textDocument": { "uri": call_uri },
                    "position": dbdoc_pos,
                }),
            )));
            let mut def_result = None;
            let mut builtin_result = None;
            let mut dbdoc_result = None;
            for _ in 0..3 {
                match recv() {
                    Message::Response(r) if r.id == 2.into() => {
                        def_result = Some(r.response_result.unwrap())
                    }
                    Message::Response(r) if r.id == 3.into() => {
                        builtin_result = Some(r.response_result.unwrap())
                    }
                    Message::Response(r) if r.id == 4.into() => {
                        dbdoc_result = Some(r.response_result.unwrap())
                    }
                    m => panic!("unexpected message {m:?}"),
                }
            }
            let def = def_result.unwrap();
            assert_eq!(
                def["uri"].as_str().unwrap(),
                path_to_file_uri(&dir.join("head.mnt"))
            );
            assert_eq!(def["range"]["start"]["line"], 0);
            assert_eq!(def["range"]["start"]["character"], 0);
            assert_eq!(def["range"]["end"]["character"], 14);
            let builtin = builtin_result.unwrap();
            assert_eq!(
                builtin["uri"].as_str().unwrap(),
                path_to_file_uri(&dir.join("builtin.mnt"))
            );
            assert_eq!(builtin["range"]["start"]["line"], 0);
            assert_eq!(builtin["range"]["start"]["character"], 0);
            assert_eq!(builtin["range"]["end"]["character"], 12);
            assert_eq!(dbdoc_result.unwrap(), Value::Null);

            // hover at the call site renders the head's db.doc markdown
            send(Message::Request(Request::new(
                5.into(),
                "textDocument/hover".to_string(),
                json!({
                    "textDocument": { "uri": call_uri },
                    "position": def_pos,
                }),
            )));
            let hover = match recv() {
                Message::Response(r) if r.id == 5.into() => r.response_result.unwrap(),
                m => panic!("unexpected message {m:?}"),
            };
            let value = hover["contents"]["value"].as_str().unwrap();
            assert!(value.contains("**`example.double`**"), "{value}");
            assert!(value.contains("Doubles its input."), "{value}");
            assert_eq!(hover["contents"]["kind"], "markdown");

            // an unknown method answers MethodNotFound, not silence
            send(Message::Request(Request::new(
                6.into(),
                "workspace/symbol".to_string(),
                json!({}),
            )));
            match recv() {
                Message::Response(r) if r.id == 6.into() => {
                    assert_eq!(
                        r.response_result.unwrap_err().code,
                        ErrorCode::MethodNotFound as i32
                    )
                }
                m => panic!("unexpected message {m:?}"),
            }

            // shutdown + exit (handle_shutdown waits for the exit note)
            send(Message::Request(Request::new(
                9.into(),
                "shutdown".to_string(),
                json!(null),
            )));
            send(Message::Notification(Notification::new(
                "exit".to_string(),
                json!(null),
            )));
            handle.join().unwrap();
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }
}
