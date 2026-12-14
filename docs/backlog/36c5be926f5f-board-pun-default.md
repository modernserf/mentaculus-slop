# #36c5be926f5f — Whether the `ui.board` pun's default flips

- **Kind**: decided, dormant
- **Status**: reopen with the first picker/preview consumer
- **Origin**: `docs/browser.md`; ADR-0104
- **Depends on**: —
- **Blocks**: ambient live board previews

## Question

ADR-0104 made the embed opt-in: a board-valued morph presents a live window only under the explicit `ui.board` view. Board links keep their `db.command` view, so navigation is unchanged. Flipping the default — board-valued morphs presenting windows automatically, the iframe-by-default posture — would trade link legibility for ambient liveness. Decide on the first surface that wants it (a board picker showing live content, a preview pane). The slideshow deck's thumbnail version is the named trigger.
