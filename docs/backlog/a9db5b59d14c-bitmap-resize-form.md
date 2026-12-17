# #a9db5b59d14c — The bitmap resize form and bitmap.blit content transforms

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: ADR-0227 / ADR-0226 (out of scope at triage); ADR-0138, ADR-0218 precedents
- **Depends on**: —
- **Blocks**: —

## Task

A bitmap's stored `bitmap.size`/`bitmap.data` have no form-driven transform in place. The precedent is the creation form's in-place transform (ADR-0138/ADR-0218): a resize form would read a target size, validate it, and write the new dimensions and data in one stamped transaction, transforming the presenting morph in place (or editing the bitmap value through a typed command). Content across a resize is not paint arithmetic: it needs `bitmap.blit` (and its cross-encoding stencil, deferred by ADR-0128) to copy the old region into the new canvas at an anchor; the form's field/growth/error mechanics should reuse the shared create skeleton rather than a fourth copy. Named out of scope by the bitmap-editor workstream; nothing built.
