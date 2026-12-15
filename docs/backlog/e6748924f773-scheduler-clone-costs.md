# #e6748924f773 — Scheduler clone costs beyond the shared task view

- **Kind**: decided, dormant
- **Status**: reopen on a measured scheduler-copy hotspot
- **Origin**: ADR-0192 (task read-view snapshots); test-perf workstream triage
- **Depends on**: a measurement showing these clones material again
- **Blocks**: nothing (test/performance only)

## Task

ADR-0192 made the task read view shared (`Arc<Checkout>`, copy-on-write only on the task's own write), removing the dominant per-fork checkpoint cost measured by the test-performance triage (48–50% of route-publication sweep time). After that change the remaining route-sweep and glossary-test time is genuine interpreter work; the adjacent scheduler copies — `ChoicePoint` vectors, `Predicate` values, and task predicate deques cloned in `capture_task`/`fork_alternative` and stored in `ParkedTask` — were not separately dominant in the post-change measurement and were deliberately left out of that workstream.

Reopen when a measurement shows these clones (rather than dispatch/unification or stored-clause reconstruction) as a material hotspot — for example the full test suite parallel wall climbs above 15s at a similar corpus size, or an isolated test spend shows scheduler copy costs above ~10%. The fix would be sharing immutable predicate/choicepoint structures (persistent collections or `Arc`) at the same seams; the existing `#ff85b09bc78a` bytecode/IR-cache item stays separate.
