# #7ebf5c6409b2 — Command-button entropy: a seeded deal button

- **Kind**: undecided
- **Status**: open
- **Origin**: `docs/demo.mnt`; ADR-0224
- **Depends on**: —
- **Blocks**: —

## Question

The match-3 games board mounts a `db.command` deal button beside the game (`demo.morph.games.deal`) whose stored command is `demo.match3.deal(demo.match3.game(), 0)` — a deterministic seed-0 deal. Randomness in the game lives in the view handle's effect clause (`use(random.in_range(seed, range.to(0, 1_000_000)))`), which the overlay's click uses to re-deal; a plain `db.command` button has no handle-side entropy, so it cannot roll a fresh seed itself.

Should there be a general way for a button to mint handle-side entropy into a command box (a seeded-command button view, or a `db.command` convention for effects), or a demo-level deal-button view for this one consumer? The lean is to wait for a second consumer — the overlay already provides the randomized re-deal, and the fixed-seed button still exercises the command path — and to prefer a view-handle wrapper over widening `db.command`'s handle unless several buttons need rolled items. Related: randomized registry constructors remain deferred as a general mechanism (`#a690af7f3e20`'s `ui.view.create` note).
