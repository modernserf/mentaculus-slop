# Reserved ADR ranges

Ranges are allocated at workstream creation, in the primary workspace: the
reservation is part of the workstream's seed commit and main advances to it,
so allocation is serialized by main's tip and a row is burned even if the
workstream is dropped. The ADR index lives in DESIGN.md; rows here only
reserve numbers.

<!-- prettier-ignore -->
| Range | Workstream | Date |
| --- | --- | --- |
| 0087-0088 | test-performance | 2026-12-06 |
| 0089-0089 | home-board | 2026-12-06 |
| 0091-0092 | font-gallery | 2026-12-06 |
| 0093-0093 | punning-docs | 2026-12-07 |
| 0094-0098 | repaint-perf | 2026-12-07 |
| 0100-0101 | screen-theme | 2026-12-07 |
| 0102-0102 | button-presets | 2026-12-07 |
| 0103-0103 | input-presets | 2026-12-08 |
| 0104-0106 | embed | 2026-12-08 |
| 0107-0108 | harness-retirement | 2026-12-08 |
| 0109-0110 | anonymous-entries | 2026-12-08 |
| 0111-0113 | entity-editor-fixes | 2026-12-08 |
| 0114-0115 | list-cons | 2026-12-09 |
| 0116-0119 | code-shape | 2026-12-09 |
| 0121-0122 | attr-patterns | 2026-12-09 |
| 0123-0125 | datom-pull | 2026-12-09 |
| 0126-0127 | section-tags | 2026-12-09 |
| 0128-0130 | bitmap-primitives | 2026-12-10 |
| 0131-0132 | geometry-shapes | 2026-12-10 |
| 0133-0134 | inspector-actions | 2026-12-10 |
| 0135-0137 | create-constructors | 2026-12-11 |
| 0138-0140 | gesture-feedback | 2026-12-11 |
| 0141-0143 | drop-targets | 2026-12-11 |
| 0144-0146 | inspector-sections | 2026-12-11 |
| 0147-0150 | inspector-layout | 2026-12-12 |
| 0155-0158 | slideshow | 2026-12-12 |
| 0159-0162 | tag-locators | 2026-12-12 |
| 0163-0166 | style-specimens | 2026-12-12 |
| 0167-0169 | theme-view | 2026-12-13 |
| 0170-0171 | runtime-fixtures | 2026-12-13 |
| 0173-0175 | sound | 2026-12-13 |
| 0176-0179 | color-editor | 2026-12-13 |
| 0180-0182 | morph-create | 2026-12-13 |
| 0183-0185 | playback-transport | 2026-12-13 |
| 0186-0187 | view-cell-plus | 2026-12-14 |
| 0188-0188 | boot-indicator | 2026-12-14 |
| 0189-0189 | db-label | 2026-12-15 |
| 0190-0191 | surface-shadows | 2026-12-15 |
| 0192-0193 | test-perf | 2026-12-15 |
| 0195-0196 | board-export | 2026-12-15 |
| 0197-0199 | derived-vocab | 2026-12-16 |
| 0200-0204 | doc-browser | 2026-12-16 |
| 0205-0209 | undo | 2026-12-16 |
| 0210-0212 | picker | 2026-12-16 |
| 0213-0215 | color-create | 2026-12-16 |
| 0216-0220 | pattern | 2026-12-16 |
| 0221-0222 | repl-create | 2026-12-16 |
| 0223-0225 | match3 | 2026-12-17 |
| 0226-0229 | bitmap-editor | 2026-12-17 |
| 0231-0232 | tick | 2026-12-17 |
| 0233-0234 | animation | 2026-12-17 |
| 0236-0237 | formatter | 2026-12-18 |
| 0239-0240 | lint | 2026-12-18 |
| 0242-0242 | hug | 2026-12-18 |
| 0244-0244 | splat-lint | 2026-12-18 |
| 0246-0246 | try-or | 2026-12-19 |
| 0247-0249 | multiline-text | 2026-12-19 |
| 0250-0252 | windowed-select | 2026-12-19 |
| 0254-0256 | type-boards | 2026-12-19 |
| 0257-0259 | ui-revisions | 2026-12-19 |
| 0260-0260 | outset-shadows | 2026-12-19 |
| 0261-0263 | inspector-fit | 2026-12-19 |
| 0265-0267 | undo-grouping | 2026-12-19 |
| 0268-0269 | mode-audit | 2026-12-20 |
| 0270-0271 | param-inspector | 2026-12-20 |
| 0272-0276 | cell-gestures | 2026-12-20 |
| 0277-0278 | tear-off-landing | 2026-12-20 |
| 0280-0282 | morph-scroll | 2026-12-20 |
| 0283-0288 | editable-entity-table | 2026-12-20 |
| 0289-0293 | inspector-nav | 2026-12-20 |
| 0296-0297 | mnt-test-fixtures | 2026-12-21 |
| 0298-0299 | type-aliases | 2026-12-21 |
| 0300-0302 | scroll-consumers | 2026-12-21 |
| 0303-0305 | entity-table-blessing | 2026-12-21 |
| 0306-0308 | namespace-migration | 2026-12-21 |
| 0309-0309 | route-corpus-fixtures | 2026-12-21 |
| 0310-0312 | interleaved-sections | 2026-12-21 |
| 0313-0316 | selection | 2026-12-21 |
| 0317-0321 | scroll-experience | 2026-12-21 |
