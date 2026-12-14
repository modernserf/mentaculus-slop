# #2f6c78a9f45e — Two-parent merge arm in `Checkout`

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: ADR-0043
- **Depends on**: —
- **Blocks**: merge semantics exercised in the prototype

## Task

Implement the two-parent arm in `Checkout` per ADR-0043: recurse to the parent states, compute the union pointwise (`U = (A ∩ X ∩ Y) ∪ ((X ∪ Y) − A)` per `(e,a,v)` presence), apply the merge transaction's explicit resolution, and resume replay. Conflicts are exactly the union state's constraint violations; the engine never chooses. The merge base is the unique greatest common ancestor, and criss-cross ambiguity rejects.
