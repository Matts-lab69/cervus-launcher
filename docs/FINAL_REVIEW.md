# Final functional review

Date: 2026-11-11. Independent read-only reviewer; no tests or GUI executed by
the reviewer. Overall specification verdict: pass with reservations. No
demonstrated corruption, security bypass or crash; three high-priority UX/flow
issues require correction before delivery.

## Review findings and disposition

| ID | Severity | Finding | Disposition |
| --- | --- | --- | --- |
| R1 | High | A failed running-game removal republishes the remove modal after local dismissal. | Final correction wave; test running removal failure without losing the entry. |
| R2 | High | Cancelling the library-folder picker leaves an empty import modal. | Final correction wave; clear only the cancelled library-import workflow. |
| R3 | High | Unconditional candidate/import model replacement on every publication can reset keyboard focus. | Final correction wave; retain equal models. |
| R4 | Low | Toast persistence compares unequal error strings and never activates. | Replace string comparison with explicit status-error state. |
| R5 | Low | Retry-save's nonempty-status guard is always true. | Show it only with pending writes and an error; no controller rewrite. |
| R6 | Low | StyledButton accent/destructive properties are inert. | Implement palette-driven interaction states while retaining its API. |
| R7 | Low | Import confirmation is possible without selection; empty scan lacks explanation. | Selection-derived enablement and explicit empty state. Keep completed summary open intentionally. |
| R8 | Low | Unused error-decoration helper, error variant and modal callback. | Remove unused API; keep the scrim input blocker intentionally. |
| R9 | Low | Legacy application-layer errors are not sourced from the Slint presentation catalog. | Preserve backend errors under the steps 1–6 constraint; do not introduce an application-to-UI dependency. |

The exact fixes, tests and scoped re-review outcomes are recorded in
`FINAL_FIX_REPORT.md` and the resumption ledger when the wave completes.

Final outcome: R1–R8 corrected; scoped re-review found no new critical/high
defect. Its remaining low R7 empty-result observation was fixed and covered by
an additional regression. Parent and independent QA repeated all four gates
on the final tree: 82 passed, zero failures. R9 remains the documented boundary
decision below, not a claim of complete backend localization.

## Additional parent integration decision

The add-folder draft should preselect the scanner's best candidate even when
the score gap is ambiguous, as the user explicitly requested; the full
candidate list remains editable. This changes only UI selection, not the
step-4 scanner ranking or the import safety policy.

## Source checks without findings

The reviewer checked typed Steam-not-installed handling, the friendly Linux
unavailability result, and Return propagation: native buttons get first
refusal, while a focused card activates its own game rather than a previously
selected row. These were accepted. Popup Tab confinement, native geometry,
pickers and Windows behavior still require manual GUI validation; no runtime
pass is inferred from compilation.

## Boundary ruling

R9 is retained as a localization backlog item, not silently treated as fixed.
Domain/application/infra errors remain backend diagnostics under the explicit
preservation requirement. Presentation labels/templates are centralized in
`ui/texts.slint`. Moving backend strings directly to `crate::ui::copy` would
invert the dependency direction. A future framework-neutral error-code/localizer
boundary is the appropriate wider change; this resumption does not redesign
steps 1–6 for a low-severity wording observation.
