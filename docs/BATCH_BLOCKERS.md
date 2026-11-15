# Current batch blockers

The repository must remain private. Two supplied third-party DLLs include
Windows profile paths; the user approved them only for the private repository.
Those DLLs already exist in private Git history: removing or replacing them in
the latest tree would not remove the historical disclosure. A separate sanitized
public history is required before publication; never rewrite the private history.

## Tutorial

Geometry and Escape handling have partial improvements. Real-window navigation
has not been verified: the X11 session was covered by a screen locker. Previous
screenshots labelled as later steps all showed the first step. Reproduce in an
unlocked or isolated display before claiming a root cause or visual coverage.
Test every step, both themes, window sizes, scaling and close behavior on Windows.
The Slint 1.18.1 test backend now sends real pointer clicks through every step,
then exercises Back and Skip successfully without X11. It does not render pixels;
no screenshot matrix or underlying cause of the earlier X11 symptom is proven.
Xvfb is unavailable and installing it system-wide requires privileges not held
by this session. The settings highlight still uses an estimated footer region.

## Unreal

Detection and INI primitives compile and have Linux tests. INI mutations are
test-only; the feature is not integrated into the UI. Safe in-flight game
updates, Windows replacement and interrupted operations require further work.
Scalability sources and limits are in `UNREAL_OPTIMIZER_RESEARCH.md`. Test all
future detection, warnings, apply and restore behavior on Windows.

## Artwork

Manual search is not enabled. The existing synchronous Windows HTTP transport
does not provide verified cancellation of an in-flight request. Implement and
test a cancellable, mockable transport before exposing a manual network action.
Automatic artwork requests remain disabled. Test eventual behavior on Windows.
The new block-transport abstraction has mock cancellation and size-limit tests,
but it does not abort a blocking WinHTTP call. Microsoft warns against closing a
synchronous request handle concurrently; a safe asynchronous ownership protocol
is required: https://learn.microsoft.com/en-us/windows/win32/api/winhttp/nf-winhttp-winhttpclosehandle
