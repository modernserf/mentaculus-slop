# #9b5380a9227e — Home board layout: narrow text column, buttons left

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: `docs/browser.md` (the demo content section); ADR-0253, ADR-0255
- **Depends on**: —
- **Blocks**: —

## Task

Re-layout the home board `demo.board`'s stored morphs: the board's topic doc (the `db.doc.view` caption morph, `demo.caption.board`) renders in a narrower text column, and the cluster link buttons (language, interface, media, showcases) move to its left instead of sitting beside/below the wide doc. Pure demo data — stored positions and sizes in `mnt/demo.mnt`, no vocabulary or view changes; the caption's `db.doc.view` params stay default. The affected goldens (the home board appears in the root screen golden) re-bless.
