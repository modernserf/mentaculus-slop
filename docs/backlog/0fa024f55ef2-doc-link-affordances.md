# #0fa024f55ef2 — Doc link resolver and affordance cues: external targets, hover, cursor, and accept feedback

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: `docs/workstreams/doc-browser.md`; ADR-0201
- **Depends on**: —
- **Blocks**: —

## Task

The entity-doc browser makes 0-item entity-box targets live. Two link-adjacent refinements remain deferred:

- **Non-entity string targets** (file/section locators such as `"stdlib.md § Bytes"` or `"adr/0027-bytes-literal.md"`) stay visually underlined but captureless/inert. A resolver or document-index/file loader that turns them into navigation or an external open is future work.
- **Link affordance feedback** — hover cursor, pressed link chrome, and drop-accept cues — is not painted. Links carry the provisional underline only; the pressed-chrome and gesture-feedback vocabulary can grow cues for live links when a concrete interaction need lands.
