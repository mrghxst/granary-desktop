; Granary NSIS hooks (ADR-0005). Tauri's "Delete the application data" checkbox in the uninstaller removes
; %APPDATA% and %LOCALAPPDATA% folders named after the bundle identifier (WebView2 data, window state). Granary keeps
; its own data under the product name (apps/desktop/src-tauri/src/paths.rs), so remove that too when the user asked for
; it. A silent uninstall (/S) leaves the box unticked and keeps all user data.
; The per-user install directory is also %LOCALAPPDATA%\Granary: the uninstaller has already deleted the program files
; it installed, and only the folders below are user data. The display restore marker (display-restore.json) is kept on
; purpose: it only exists if a display change still needs repairing at the next start.
; Refresh tokens live in Windows Credential Manager (service "Granary"); removing a server in the app
; deletes its token, the uninstaller does not touch Credential Manager.
; Tauri's template keeps the install-location key (HKCU\Software\<publisher>\<product>) unless app data is deleted;
; it is not user data, so a real uninstall (not an update) always removes it (phase-9 review M2).

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegKey SHCTX "${MANUPRODUCTKEY}"
    DeleteRegKey /ifempty SHCTX "${MANUKEY}"
  ${EndIf}
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    SetShellVarContext current
    RmDir /r "$APPDATA\Granary"
    RmDir /r "$LOCALAPPDATA\Granary\logs"
    RmDir /r "$LOCALAPPDATA\Granary\shader-cache"
    RMDir "$LOCALAPPDATA\Granary"
  ${EndIf}
!macroend

; Let NSIS paint option captions so Windows cannot override them with black text.
!macro GRANARY_OPTION HANDLE
  System::Call 'uxtheme::SetWindowTheme(p ${HANDLE}, w "", w "")'
  SetCtlColors ${HANDLE} EEEEF0 141416
!macroend

; Native wizard and passive updater share the same palette and progress control.
!macro GRANARY_PAGES PREFIX
Function "${PREFIX}GranaryFrame"
  Push $0
  System::Call 'dwmapi::DwmSetWindowAttribute(p $HWNDPARENT, i 20, *i 1, i 4)'
  SetCtlColors $HWNDPARENT EEEEF0 141416
  SetCtlColors $mui.Branding.Text A4A4AF 141416
  SetCtlColors $mui.Header.Background EEEEF0 141416
  SetCtlColors $mui.Header.Text EEEEF0 141416
  SetCtlColors $mui.Header.SubText B9B9C2 141416
  ; Remove the etched white dividers from both MUI page sizes.
  System::Call 'user32::SetWindowPos(p $mui.Line.Standard, p 0, i 0, i 0, i 0, i 0, i 6)'
  System::Call 'user32::SetWindowPos(p $mui.Line.FullWindow, p 0, i 0, i 0, i 0, i 0, i 6)'
  SetCtlColors $mui.Branding.Background A4A4AF 141416
  GetDlgItem $0 $HWNDPARENT 1
  System::Call 'uxtheme::SetWindowTheme(p r0, w "DarkMode_Explorer", p 0)'
  SetCtlColors $0 EEEEF0 29292F
  GetDlgItem $0 $HWNDPARENT 2
  System::Call 'uxtheme::SetWindowTheme(p r0, w "DarkMode_Explorer", p 0)'
  SetCtlColors $0 EEEEF0 29292F
  GetDlgItem $0 $HWNDPARENT 3
  System::Call 'uxtheme::SetWindowTheme(p r0, w "DarkMode_Explorer", p 0)'
  SetCtlColors $0 EEEEF0 29292F
  Pop $0
FunctionEnd

Function "${PREFIX}GranaryPage"
  Push $0
  Push $1
  FindWindow $0 "#32770" "" $HWNDPARENT
  SetCtlColors $mui.Header.SubText B9B9C2 141416
  SetCtlColors $0 EEEEF0 141416
  System::Call 'user32::GetWindow(p r0, i 5) p .r1'
  ${While} $1 != 0
    SetCtlColors $1 EEEEF0 141416
    System::Call 'uxtheme::SetWindowTheme(p r1, w "DarkMode_Explorer", p 0)'
    System::Call 'user32::GetWindow(p r1, i 2) p .r1'
  ${EndWhile}
  Pop $1
  Pop $0
FunctionEnd

Function "${PREFIX}GranaryProgress"
  Call ${PREFIX}GranaryPage
  ; PBM_SETBARCOLOR and PBM_SETBKCOLOR require an unthemed progress control.
  System::Call 'uxtheme::SetWindowTheme(p $mui.InstFilesPage.ProgressBar, w "", w "")'
  SendMessage $mui.InstFilesPage.ProgressBar 0x0409 0 0xF0EEEE
  SendMessage $mui.InstFilesPage.ProgressBar 0x2001 0 0x34342D
  SetCtlColors $mui.InstFilesPage.Log EEEEF0 202024
  !if "${PREFIX}" == ""
    ${If} $PassiveMode = 1
      !insertmacro MUI_HEADER_TEXT "Updating Granary" "Granary will reopen when the update is complete."
    ${EndIf}
  !endif
FunctionEnd
!macroend

!macro GRANARY_COVER PAGE TITLE
  ShowWindow $mui.${PAGE}Page.Image ${SW_HIDE}
  ShowWindow $mui.${PAGE}Page.Title ${SW_HIDE}
  ShowWindow $mui.${PAGE}Page.Text ${SW_HIDE}
  Push $0
  Push $1
  ${NSD_CreateIcon} 22u 20u 32u 32u ""
  Pop $0
  SetCtlColors $0 EEEEF0 141416
  ${NSD_SetIconFromInstaller} $0 $1
  ${NSD_CreateLabel} 22u 58u 264u 32u "${TITLE}"
  Pop $0
  CreateFont $1 "Segoe UI" 22 700
  SendMessage $0 ${WM_SETFONT} $1 1
  SetCtlColors $0 EEEEF0 141416
  Pop $1
  Pop $0
!macroend

!macro GRANARY_SKIN
  !insertmacro GRANARY_PAGES ""
  !insertmacro GRANARY_PAGES "un."
  Function GranaryWelcome
    !insertmacro GRANARY_COVER Welcome "Install Granary"
    Push $0
    ${NSD_CreateLabel} 23u 96u 258u 36u "Granary will be installed for your Windows account."
    Pop $0
    SetCtlColors $0 C0C0CB 141416
    Pop $0
  FunctionEnd
  Function GranaryFinish
    !insertmacro GRANARY_COVER Finish "Granary is ready"
    ShowWindow $mui.FinishPage.Run ${SW_HIDE}
    ShowWindow $mui.FinishPage.ShowReadme ${SW_HIDE}
    ${NSD_CreateCheckbox} 23u 100u 258u 16u "Open Granary"
    Pop $mui.FinishPage.Run
    ${NSD_CreateCheckbox} 23u 124u 258u 16u "$(createDesktop)"
    Pop $mui.FinishPage.ShowReadme
    ${NSD_Check} $mui.FinishPage.Run
    ${NSD_Check} $mui.FinishPage.ShowReadme
    !insertmacro GRANARY_OPTION $mui.FinishPage.Run
    !insertmacro GRANARY_OPTION $mui.FinishPage.ShowReadme
  FunctionEnd
  Function GranaryLicense
    Call GranaryPage
    ; The rich edit uses a separate background brush and foreground format.
    SendMessage $mui.LicensePage.LicenseText 0x0443 0 0x242420
    Push $0
    System::Alloc 92
    Pop $0
    ; CHARFORMATW, CFM_COLOR. Apply to the entire document via EM_SETCHARFORMAT.
    System::Call '*$0(i 92, i 0x40000000, i 0, i 0, i 0, i 0xF0EEEE)'
    SendMessage $mui.LicensePage.LicenseText 0x0444 4 $0
    System::Free $0
    Pop $0
  FunctionEnd
!macroend
