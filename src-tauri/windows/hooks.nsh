; NSIS hooks for the Tauri installer (bundle > windows > nsis > installerHooks).

!macro NSIS_HOOK_PREINSTALL
  ; Updates (/UPDATE, from the widget) copy over the old version without
  ; uninstalling it first: remove the bundled runtime, so packages the new
  ; version no longer has do not stay behind. Extensions and tool servers live in
  ; %LOCALAPPDATA%\de.aar.ui, settings in %APPDATA%\de.aar.ui - not here.
  ; The widget ends aar and its tool servers before it starts the update; files
  ; still in use (manual install over a running app) are simply copied over.
  ${If} $INSTDIR != ""
  ${AndIf} ${FileExists} "$INSTDIR\${MAINBINARYNAME}.exe"
  ${AndIf} ${FileExists} "$INSTDIR\python\python.exe"
    RMDir /r "$INSTDIR\python"
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; "Beim Anmelden an Windows starten" (src-tauri/src/autostart.rs).
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Aar"
!macroend
