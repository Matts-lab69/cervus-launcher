# Unreal optimizer research

This is research, not an enabled optimization feature. The local prototype has
not been integrated or validated for Windows and must not modify game files.

Epic documents scalability groups and the effect of view distance and shadow
quality in its [scalability reference](https://dev.epicgames.com/documentation/unreal-engine/scalability-reference-for-unreal-engine?application_version=5.8).
The prototype explores `sg.ViewDistanceQuality` and `sg.ShadowQuality` in
`[ScalabilityGroups]`; their actual effect and whether a game respects them
depend on the game and its engine version. No universal RAM saving is guaranteed.

Epic's [configuration file documentation](https://dev.epicgames.com/documentation/unreal-engine/configuration-files-in-unreal-engine?application_version=5.8)
describes configuration hierarchies and saved settings, not a universal path for
all packaged games. The active settings location must be identified reliably
before any production write. No anti-cheat compatibility is assumed.

Before enabling this feature: independently review and test crash recovery,
Windows atomic replacement, pre-existing settings, modified files, protected
directories, game updates, symlinks/reparse points and user-visible consent.
