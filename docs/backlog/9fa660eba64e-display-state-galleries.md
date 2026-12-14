# #9fa660eba64e — Display-state galleries: focus, hover, and the caret

- **Kind**: decided, unbuilt (remainder)
- **Status**: open
- **Origin**: `docs/testing.md`; ADR-0101, ADR-0111, ADR-0139
- **Depends on**: real need
- **Blocks**: golden coverage of focus and hover states

## Task

The presentation-context override is decided (ADR-0101): a carrier's `test.setup(path, carrier)` clauses apply on each golden's fresh render session, keyed by path. The focused-row caret resolved database-side (ADR-0111): the view declares its focus param, the render emits one caret annotation, and the frame hoist paints it. What remains is focus and hover depiction proper — `SetFocus`-mechanic presentation, not database state — which needs either a database-state spelling or a machinery override, decided with real need. The pressed-chrome prop (ADR-0139) names hover as the same-prop follow-up.
