# ADR-0101: Screenshot setup — presentation-context clauses keyed by golden path

- **Status**: Accepted
- **Date**: 2026-12-07

## Context

The screenshot suites render stored state only. Gallery boards depict stored data; the driver goldens render the presented screen as stored; `render_isolated` renders a view invocation as stored. Anything that is _presentation context_ — focused, hovered, or themed — cannot be depicted: there is no mechanism to render a component _as if_. testing.md explicitly deferred the question to "the dark-mode work", which raises it in its most pressing form: a dark golden of the demo screen requires the runner to flip the screen to `demo.theme.dark()` before rendering, without mutating the stored demo data the other goldens render from, and without one golden's context leaking into another's.

The triage sketch attempted a pun: an arity-2 `test.screenshot("path", _)` clause item beside the attr value on the carrier, the clause's second slot binding the carrier so a subject-open `ui.screen.set_theme` could complete against it — the `db.command` gesture-context precedent, the runner playing the click.

## Decision

**Screenshot setup is a carrier clause keyed by golden path, under its own attr: `test.setup(path, carrier)`.**

- **The pun was spiked and rejected by the engine.** The attr value (the path string) and the arity-2 clause would be two values on one `(entity, test.screenshot)` pair; `db.constraint.one` (ADR-0009, verified at commit) rejects the seed transaction — `ConstraintViolation { constraint: One }`, reproduced against a minimal carrier and cited here as the spike's evidence. Cardinality one is load-bearing: it is what makes the manifest scan's one-path-per-carrier read single-valued (`db.command.batch`'s card-one constraint is the same posture). Relaxing the attr to admit the pun trades a verified invariant for sugar; the spike's verdict is the documented fallback.
- **`test.setup` is a separate clause-valued attr on the carrier entity** (`db.attr.type(predicate())`, no cardinality constraint — an entity may carry one setup per golden path). The head's first slot is the golden path it sets up, a **ground string** — the unification the runner applies is equality, which is the path key: a multi-golden carrier (the gallery boards are twelve goldens on their board entities' siblings) cannot leak one golden's setup into another's. A variable or non-string head path would match every golden of the carrier — exactly the leak the key exists to prevent — so the runner rejects it loudly instead of unifying it. The head's second slot binds the carrier: the body completes any subject-open command against it, the `db.command` gesture-context precedent — the runner is the click. The screen singleton's setup, the mechanism's first instance:

  ```
  test.screenshot("docs/screenshots/demo-dark.png")
  test.setup("docs/screenshots/demo-dark.png", carrier)::
      ui.view.complete(full, ui.screen.set_theme(demo.theme.dark()), db.command.batch(), carrier)
      db.command.execute(_, full)
  end
  ```

- **Runner ordering: setups run on the carrier's fresh render session before the render.** Each manifest golden now renders on its own template-machine clone (the same disk content the manifest scan read — clones are already how board and screen carriers rendered); the runner applies the carrier's matching setups to that session first, then renders. The setup commits database state (`ui.screen.set_theme` rides the ordinary command flow — stamped, undoable, delta-fan-out-able), and the render reads it: the theme resolves at draw time (ADR-0002/0100), so the flip reaches the pixels through the existing pipeline. No golden shares a session, so a setup cannot outlive its golden — the isolation the per-test rollback gives the `.mnt` runner (ADR-0064), here by fresh-session construction.
- **This resolves testing.md's deferred display-state question** (the framing, not every case): the screenshot machinery grows a presentation-context override, and its shape is _setup clauses on the carrier, keyed by path, applied on a fresh session_. Theme is the first context. Focus and hover — display state (ADR-0052's `SetFocus` mechanic), not database state — do not ride this mechanism as-is; depicting them needs either a database-state spelling or a machinery override, a follow-up decision with real need. What the mechanism deliberately does not do: mutate the stored demo (the setup runs on the render session, never on the seed), and touch the browser e2e (self-consistency assertions only, per the layer contract).

## Consequences

**Easier**: the dark full-screen golden exists — `docs/screenshots/demo-dark.png`, carried by the screen singleton, chrome and presented board in frame, the setup flipping to `demo.theme.dark()` — and the gallery keeps its single light golden (goldens are few; the dark gallery variant is not added). Any future presentation context that is database state rides the same one-attr mechanism with no runner change. The manifest scan is untouched: `test.screenshot` remains a clean string attr.

**Harder**: the runner now lowers and drives stored clauses outside the interpreter suite — a second consumer of `stored_clause_body` beside the glossary test harness, sharing its failure posture (not-runnable and thrown setups are loud runner errors, never silent skips). Setup clauses are executed code in a data file: their effects are real transactions on a real session, so a setup that writes beyond its carrier's presentation context is a bug the goldens' determinism will surface, not contain.

**Follow-up work**: focus/hover depiction (display state) waits for its own need; the palette row that would let a human do what the setup does mechanically is demo-level work under ADR-0100's vocabulary.
