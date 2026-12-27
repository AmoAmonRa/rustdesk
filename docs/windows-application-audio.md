# Share one Windows application's audio

On the Windows computer whose desktop is being shared:

1. Start the application you want to share.
2. Open RustDesk **Settings → General → Audio input device**.
3. Choose `Application: <name>.exe [<process ID>:<start time>]`.
4. Connect normally, with audio permission enabled and sound enabled on the viewer.

While connected, click **Shared audio** below **Permissions** in the Windows
sharing window to select another app, System sound, or a microphone. The change
applies immediately to all connected viewers without disconnecting the share.
The menu refreshes its app list every time it opens. It is disabled during a
voice call, which temporarily owns the audio input.

The selected process and its child processes are captured. For a browser, choose
the main browser process to include its audio subprocesses. This selects a process
tree, so it does not isolate individual browser tabs or windows in that tree.
The list only includes processes with a Windows playback audio session, including
paused sessions. Unrelated background processes and expired sessions are filtered
out, and repeated sessions for the same process appear once. Apps playing on any
active Windows output device are included. Start audio in the app if it is not
listed, then reopen the Shared audio menu. The currently selected app remains
visible even if its audio session ends. Labels show the app name and process ID;
the saved process start time is hidden in the UI.

Choose **System Sound** to return to sharing all system audio, or select a
microphone to use the existing input-device capture path.

## Requirements and limits

- Requires Windows build 20348 or newer (including Windows 11). Earlier Windows
  versions keep their existing audio sources and do not list applications.
- Restarting the selected application requires selecting its new process. The
  start time prevents a recycled process ID from sharing a different application.
- A missing, exited, inaccessible, or unsupported application source fails closed:
  RustDesk does not fall back to system audio or a microphone. Capture errors go
  to RustDesk's log. A silent application produces silence.
- The selection applies to the desktop's outgoing audio for all connected viewers.
  It is not a per-viewer preference. Voice calls retain their existing input path;
  application entries are omitted from the voice-call device picker.
- No rendezvous/relay server, shared submodule, wire-format, or viewer changes are
  required. Receivers continue to receive ordinary stereo Opus audio.

The capture uses Microsoft's
[process loopback API](https://learn.microsoft.com/en-us/windows/win32/api/audioclientactivationparams/ns-audioclientactivationparams-audioclient_process_loopback_params).

## Validation

The new Windows module was compiled separately against the project's locked
`windows` 0.61.1 and `windows-core` 0.61.0 on
Windows 11 build 26100. Four tests passed, including the explicitly run desktop
smoke test: source parsing, rejection of a mismatched process start time, and
receiving silent 48 kHz stereo frames from a silent process followed by shutdown.
The fourth checks that a running process without an audio session is omitted.
The test executable's imports were also checked to confirm that the newer
`ActivateAudioInterfaceAsync` export is resolved dynamically.
This is a module test, not an end-to-end RustDesk/Flutter build or an audible
two-application isolation test.

The full application build was not completed in this workspace: Flutter, the
generated native Flutter bridge, and the configured VCPKG native dependencies
are absent. The full Cargo check was stopped during dependency fetching after
confirming those missing prerequisites. No Windows installer or executable is
included with this change.

In a fully configured RustDesk development environment, run:

```powershell
cargo test --lib --features flutter application_audio
cargo test --lib --features flutter captures_only_silence_from_a_silent_process_and_stops -- --ignored
```

The second test needs a running Windows desktop audio engine. For an end-to-end
check, run two applications with distinguishable audio that you have permission
to use, select one, and verify at a connected viewer that only it is heard. Then
switch to System Sound, test a microphone and a voice call, close the selected
application, and confirm sharing stays silent until another source is selected.
Repeat with the installed Windows service and the portable client.

## Regression surface

- `src/platform/windows/application_audio.rs`: new Windows-only capture worker,
  process discovery and lifetime validation. COM interfaces stay on their worker
  thread; capture stops before the existing encoder worker is dropped.
- `src/platform/windows.rs`: exports the new Windows module.
- `src/ui_interface.rs`: adds application sources to Windows' existing source list.
- `flutter/lib/common/widgets/audio_input.dart`: filters those entries from the
  Windows voice-call picker and formats application labels without start times.
  The selected application stays visible if its audio session ends. Other
  platforms retain their existing lists.
- `flutter/lib/desktop/pages/desktop_setting_page.dart`: displays those compact
  labels in Windows' existing settings dropdown.
- `flutter/lib/desktop/pages/server_page.dart`: adds the Shared audio menu to
  connected Windows desktop shares; the existing permission and remote-input
  restrictions still apply. The new widget reloads sources on open and uses the
  existing `audio-input` setter, whose IPC handler restarts capture in place.
- `src/lang/*.rs`: adds only the three new menu labels, with empty translations.
- `src/server/audio_service.rs`: this is the desktop client's outgoing capture
  service, not the separate RustDesk server project. A thin Windows-only branch
  selects process capture when configured and no voice call overrides the source.
  System audio and microphone capture still use the existing CPAL implementation.
- `Cargo.toml` and `Cargo.lock`: enable the needed Windows API bindings and add `windows-core`
  for the COM completion-handler implementation macro.
