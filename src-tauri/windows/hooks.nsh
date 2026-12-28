!macro NSIS_HOOK_PREINSTALL
  ; Before installing or upgrading over an existing Vectra installation:
  ; cleanly stop Vectra's own Mihomo subprocess, restore any Vectra-owned Windows system proxy,
  ; and clean up Vectra's virtual TUN adapter WITHOUT touching %APPDATA%\app.vectra.proxy.
  IfFileExists "$INSTDIR\vectra.exe" 0 vectra_preinstall_done
    nsExec::ExecToStack '"$INSTDIR\vectra.exe" --uninstall-cleanup'
    Pop $0
    Pop $1
  vectra_preinstall_done:
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; Create an emergency Windows system proxy recovery shortcut under Start Menu -> Vectra
  CreateDirectory "$SMPROGRAMS\Vectra"
  CreateShortcut "$SMPROGRAMS\Vectra\恢复 Windows 系统代理.lnk" "$INSTDIR\vectra.exe" "--restore-proxy" "$INSTDIR\vectra.exe" 0
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; Before removing program files (on both uninstall and upgrade):
  ; 1) Stop ONLY Vectra's own Mihomo process
  ; 2) Restore Windows system proxy to pre-Vectra snapshot if still owned by Vectra
  ; 3) Remove Vectra's Wintun virtual adapter if present
  ; User data (%APPDATA%\app.vectra.proxy) is NEVER touched here; uninstall data deletion
  ; is strictly gated by the unchecked-by-default "Delete app data" confirmation checkbox
  ; and always skipped during upgrades ($UpdateMode = 1).
  IfFileExists "$INSTDIR\vectra.exe" 0 vectra_preuninstall_done
    nsExec::ExecToStack '"$INSTDIR\vectra.exe" --uninstall-cleanup'
    Pop $0
    Pop $1
  vectra_preuninstall_done:
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    Delete "$SMPROGRAMS\Vectra\恢复 Windows 系统代理.lnk"
    RMDir "$SMPROGRAMS\Vectra"
  ${EndIf}
!macroend
