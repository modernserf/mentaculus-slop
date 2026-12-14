# #5cf125b7e61d — Per-section routing and handler props

- **Kind**: decided, dormant
- **Status**: reopen when real views accumulate dispatch boilerplate
- **Origin**: ADR-0052, ADR-0054
- **Depends on**: measured need
- **Blocks**: less handler-side dispatch code

## Question

The current protocol has one handler per view, which pushes sub-section routing into handler code, and leaf-reacts-and-informs-group patterns forward explicitly because non-capturing sections are transparent. If real views accumulate that boilerplate, two additive refinements are named: per-section handler props or a routing-table attr for dispatch, and a precomputed static climb (address the first capturing ancestor of the deepest containing section) for routing. Both are protocol changes, not redesigns; neither is warranted before the boilerplate is measured.
