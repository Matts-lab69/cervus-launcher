# Aurora/glass redesign execution report

Status: in progress. Approved plan:
`dfd68826-5525-493f-86a5-272d618a5b7e` in OpenChamber project knowledge.
Workspace: `<REPOSITORY_ROOT>`; no commits.

## Block 1: visual integration

- Backward-compatible visual preferences use the existing config/controller
  persistence path. The old preference callback remains unchanged; a separate
  visual callback carries accent, system-accent choice, reduced effects and size.
- The approved eight presets are fixed; an invalid edited accent preserves the
  previous valid value. Windows registry reading is read-only and cfg-gated.
- Startup selects Todos through the established configuration update path.
- A dedicated bounded media worker prepares PNG/JPEG thumbnails and selected
  64px Gaussian blur. The Slint view no longer decodes original covers.
- The coordinator shares filtered/sorted ordering with the view, validates
  visible ranges, checks generations, and publishes only prepared images/model
  rows/banner state. It does not reset form/workflow/search state on completion.
- Queue/results are bounded at32, prepared-image cache at96, negative cache at256.
  File/dimension/allocation limits apply before decoding. Disk cache identity is
  per generated PNG, not shared between thumbnail widths.
- Cached output uses internal UUID names, checked components, owned atomic
  temporary files and source/output identity checks. This is not a claim of
  race-proof protection against another process running as the same OS user.
- Existing card/detail Image items were explicitly bounded to their slots after
  the real-cover probe revealed intrinsic-size overflow.

### Actual parent verification

The pre-foundation Block1 snapshot passed the four ordered gates: fmt, locked build,113tests, strict
all-target Clippy. Protected application/domain/infrastructure and existing
functional test hashes match. Logs under the external target:
`aurora-redesign/block-1/`.

Parent dependency verification reconstructed the pre-edit manifest/lock IN MEMORY
by removing only the authorized direct image line/root dependency-list entry.
Both reconstructed SHA256 hashes exactly match the saved baseline: no other
manifest changes and no changed locked packages.

An isolated actual launcher run with three original generated covers confirmed
thumbnail generation, a width64 selected blur, saved section3 reset to Todos,
and normal close exit0. Parent inspected
`aurora-redesign/block-1/native/prepared-covers.png` after correcting image bounds.
No games were run and no user library was used.

Block1 functional re-review closed all five findings as addressed. Its security
review found no confirmed high/medium findings. The implementation is not a
completed-redesign claim: composition review, exhaustive captures and final
0/50/500 first-frame measurements remain pending.

## Block 2: foundation in progress

Original Path icons, glass primitives, bounded Aurora layers, dynamic accent
foreground selection and updated composite-contrast tests are implemented.
The eight contrast/source-contract tests pass. The independent foundation
review could not complete because its service returned `Free usage limit reached`;
this is not an approval or a clean review.

## Block 3: current composition snapshot

Navigation/sidebar, header plus menu, compact toolbar, variable-sized cards and
detail are wired. Below1000 logical pixels, detail replaces the library content.
Settings exposes visual preferences; form/import bodies are separate components;
import presentation uses an explicit Rust enum rather than translated strings.
Form cover preview preparation reuses the background worker; it never decodes an
SVG or original raster image in the UI thread. Windows font selection is cfg-gated
and uses existing registry access; Windows runtime behavior remains unverified.

Latest actual parent gates: fmt PASS, locked build PASS,123tests PASS, strict
all-target Clippy PASS. Protected source and existing functional test hashes
match. Logs: external target `aurora-redesign/block-3-current/`.

A native0-game benchmark smoke observed the actual useful-frame marker, rendering
completion and thumbnail-readiness events and exited0 through an owned-process
stdin finish handshake. The observer retains conservative screenshot sampling
bounds; AfterRendering is not presentation. This is harness validation, not final
performance evidence. Data: `block-3-current/native-smoke/trial/`.

The current actual-app three-cover probe generated media and a compact-detail
screenshot but failed to close normally via Alt+F4 within its deadline. Its own
child was terminated during cleanup. This regression/automation issue remains
unresolved and must not be hidden by the benchmark's separate finish handshake.

## Remaining acceptance work

- Diagnose and verify actual-app native closure and compact layout/action reachability.
- Complete independent foundation/composition review and security re-review.
- Finish remaining visual details and verify every interaction in the actual app.
- Expand the visual fixtures and generate/individually inspect768captures.
- Run0/50/500cold/warm five-trial measurements against the final composition.
- Repeat final gates and update the Windows evidence checklist honestly.

No final-design screenshot matrix or final performance result is claimed. The
review-service usage limit currently prevents the required delegated review.

## Boundaries

- Windows font, DPI and registry behavior are not runtime-verified on Linux.
- SVG cover sources currently use a name-derived placeholder rather than
  synchronous parsing or adding a new rasterizer dependency.
- Slint AfterRendering is render completion before buffer presentation; final
  performance reporting must distinguish it from a visible-frame observation.
- Final acceptance still requires all later plan blocks and their gates.
