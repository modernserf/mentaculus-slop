# Workstream: test-performance

Charter (seeded from triage in the primary workspace).

## Problem

`cargo test` has gotten slow again. We want to know where slowdowns
accumulate before changing anything, and we are context-constrained: all
work happens in small, individually-landable chunks.

## Constraints

- One chunk per pi session; each chunk ends with gates green
  (`cargo +nightly fmt && cargo test && npx prettier --check "**/*.md"`).
- Fresh sandbox: run `bin/setup-env` once, first thing, before any gates
  (installs rustup nightly + prettier that the stock kit image lacks).
- Measure first; no speculative optimization.
- Structural changes to test infrastructure need an ADR (range reserved:
  see docs/adr/RESERVED.md).

## Chunk plan

1. **Baseline.** Time the full suite. Break down by test target
   (lib unittests, main unittests, doc tests) and, within targets, by
   test using nightly `cargo test -Zunstable-options -- --report-time`.
   Record numbers and the top-10 slowest tests in this file.
2. **Classify.** Split the cost into compile/link time vs. execution
   time. Note whether slowness is per-test (repeated parsing of
   glossary/docs?) or per-binary (link times, build script).
3. **Propose.** Pick the single largest accumulator; write the fix
   proposal (ADR if structural, otherwise a normal commit).
4. **Implement.** One slice per session, re-measuring after each.

## Baseline

(filled in by chunk 1)
