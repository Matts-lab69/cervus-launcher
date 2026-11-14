# Security review integration

Date: 2026-11-11. Read-only security agent review plus parent verification.
No critical or high-confidence high-severity issue was reported.

## Findings retained as follow-up

| Severity | Evidence | Finding / disposition |
| --- | --- | --- |
| Low | `src/infra/steam_process.rs`, `RunningProcess::stop` | Steam stops only corroborated owned processes from its observed set. Newly created/unobserved descendants can survive. Retain fail-closed ownership and document this limit; no universal tree-stop claim. |
| Low | `src/infra/library_store.rs`, `write_document` | A stale fixed-name `.toml.tmp` blocks a subsequent save rather than truncating unknown data. Unique owned temporary names/recovery are backlog; original remains intact. |
| Low | `.github/workflows/ci.yml` | Actions use version tags rather than immutable SHA pins. Pinning and advisory scanning are hardening backlog; token permission is read-only. No CI has run. |
| Low | `src/infra/library_store.rs`, `atomic_write_bytes` | File contents are flushed before rename, but parent-directory power-loss durability is not established. No integrity failure during a normal replace is claimed. |

## Corrected or rejected observations

- Log-record CR/LF injection was addressed by escaping line endings in the
  minimal logger, preserving one physical line per event.
- The reported native-child PID-reuse race is not substantiated: `Child`
  retains its process handle throughout `try_wait` and `taskkill`; Steam
  likewise retains `OwnedHandle`. Microsoft documents `dwProcessId` as valid
  until all handles close and the object is freed. Parent checked the actual
  documentation: <https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/ns-processthreadsapi-process_information>.
  Retaining those handles remains an invariant. This does not guarantee every
  descendant is stopped or eliminate a benign exit-versus-taskkill failure.

## Checks and uncertainty

The review confirmed direct `.exe` dispatch without a shell; conservative
`.bat`/`.cmd`/`.lnk` metacharacter validation; absolute Windows utility paths;
scanner link/reparse rejection; bounded Steam reads and path validation;
UUID cover destinations; exclusive backup/temp creation; original preservation
on corruption; and no library writes after a failed load.

Potential untrusted network roots in local Steam metadata and backup-name
exhaustion were hypotheses, not demonstrated vulnerabilities. The inputs are
local-user data; these remain hardening considerations, not verified remote
attack surfaces. No credentials were found in the reviewed application files.

Windows process APIs, access rights, registry behavior and runtime stopping
were not exercised on Linux. Dependency advisories were not scanned and no
additional audit tool was installed. The existing steps 1–6 were not rewritten
to chase unverified low-confidence hypotheses.
