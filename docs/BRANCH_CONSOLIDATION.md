# Consolidation audit

The source snapshot was prepared from the current local main working tree,
with all newer audited changes preserved. The existing private GitHub main
was compared file-by-file to the historical local code tree; all 126 tracked
code/configuration files matched that older local version. This update
descends from the existing remote main without replacing its history.

Local refs were examined by ancestry:

- `auto/cervus-final`, `pulido-defectos`, `redesign-wip`,
  `wip-accesos`, `openchamber/cervus-memory-dhat` and
  `openchamber/cervus-memory-skia`: earlier ancestors of local main.
- `openchamber/cervus-tutorial-audit`: same historical tip as local main.
- `cierre-final`: one unique historical commit. Its useful contrast
  improvements for sidebar and input controls were adapted in newer main.
  Other contrast variants were not copied over the newer interface without
  native verification. Its shortcut filesystem rewrite remains excluded
  because COM, ACL, temporary-file ownership, and native Windows behavior
  were not verified. The branch is retained locally; no historical branch,
  worktree, or backup was deleted.

The current source-only tree excludes local logs, project backups, data,
unreviewed historical reports/captures, compiled modules and optional DLL
payloads. Existing private remote history is not rewritten. This prevents
adding old payload objects or personal artifacts in this update; it does not
sanitize older commits.
