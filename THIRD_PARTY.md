# Third-party materials and source-only distribution

This tree contains Cervus source, its Cargo dependency lockfile, and an historical
integrity manifest for an optional OptiBep archive. It contains no packaged
OptiBep, BepInEx, .NET runtime DLLs, or other optional executable payloads.
No optional binary package is required to build or run Cervus. The automatic
optimizer, install, uninstall, and recovery operations are disabled.

Historical local OptiBep bundles included BepInEx under LGPL 2.1-or-later
according to their included BepInEx license. This does not establish the
licensing terms for other bundled components. The historically included
`Gee.External.Capstone.dll` copies in the IL2CPP variants have unresolved
origin and redistribution status. The archive and per-file SHA-256 values in
`assets/optibep-manifest.json` establish identity of bytes only: they are not
permission to redistribute, publisher authorization, or signature verification.

Existing private history may contain old bundled assets. This source-only
update removes them from the current tree, not from historical commits.
Do not redistribute historical archives or binary payloads, and obtain any
separately licensed optional dependency directly from its verified upstream
provider under its applicable terms. Do not install mods where the game's
publisher does not authorize them; Cervus does not fetch or install such
payloads.

Cargo dependencies remain pinned in `Cargo.lock` and are obtained through
Cargo's usual dependency resolution. Their respective upstream licenses
apply. This note is not a blanket license clearance.
