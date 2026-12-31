!macro NSIS_HOOK_POSTINSTALL
  ; Register $INSTDIR in HKCU\Environment\Path without NSIS 1024-char truncation and preserving REG_EXPAND_SZ
  System::Call 'Kernel32::SetEnvironmentVariable(t "RUSTYFOX_INSTDIR", t "$INSTDIR")'
  nsExec::ExecToLog `"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -Command "$$d=($$env:RUSTYFOX_INSTDIR).TrimEnd('\'); if($$d){ $$k=[Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment',$$true); if($$k){ try { $$v=[string]$$k.GetValue('Path','',[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames); $$p=@($$v -split ';' | Where-Object { $$_.Trim() -ne '' }); if(-not ($$p | Where-Object { $$_.TrimEnd('\') -ieq $$d })){ $$p+=$$d; $$k.SetValue('Path',($$p -join ';'),[Microsoft.Win32.RegistryValueKind]::ExpandString) } } finally { $$k.Close() } } }"`
  Pop $0
  ; Broadcast WM_SETTINGCHANGE (0x001A) to HWND_BROADCAST (0xFFFF) using SendMessageTimeoutW
  ; with SMTO_ABORTIFHUNG (0x0002) and a short 200ms timeout: skips hung windows immediately
  ; while keeping the UTF-16 "Environment" lParam pointer valid for the synchronous call.
  System::Call 'user32::SendMessageTimeoutW(p 0xFFFF, i 0x001A, p 0, w "Environment", i 0x0002, i 200, *p .r0)'
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    System::Call 'Kernel32::SetEnvironmentVariable(t "RUSTYFOX_INSTDIR", t "$INSTDIR")'
    nsExec::ExecToLog `"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -Command "$$d=($$env:RUSTYFOX_INSTDIR).TrimEnd('\'); if($$d){ $$k=[Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment',$$true); if($$k){ try { $$v=[string]$$k.GetValue('Path','',[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames); $$p=@($$v -split ';' | Where-Object { $$_.Trim() -ne '' -and $$_.TrimEnd('\') -ine $$d }); $$next=($$p -join ';'); if($$next -ne $$v){ $$k.SetValue('Path',$$next,[Microsoft.Win32.RegistryValueKind]::ExpandString) } } finally { $$k.Close() } } }"`
    Pop $0
    System::Call 'user32::SendMessageTimeoutW(p 0xFFFF, i 0x001A, p 0, w "Environment", i 0x0002, i 200, *p .r0)'
  ${EndIf}
!macroend
