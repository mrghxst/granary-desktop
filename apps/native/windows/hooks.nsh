; Granary NSIS hooks (ADR-0005). Tauri's "Delete the application data" checkbox in the uninstaller removes
; %APPDATA% and %LOCALAPPDATA% folders named after the bundle identifier (WebView2 data, window state). Granary keeps
; its own data under the product name (apps/native/src/paths.rs), so remove that too when the user asked for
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
    RmDir /r "$LOCALAPPDATA\Granary\artwork"
    RMDir "$LOCALAPPDATA\Granary"
  ${EndIf}
!macroend

; Let NSIS paint option captions so Windows cannot override them with black text.
!macro GRANARY_OPTION HANDLE
  System::Call 'uxtheme::SetWindowTheme(p ${HANDLE}, w "", w "")'
  SetCtlColors ${HANDLE} EEEEF0 141416
!macroend

; Use the wizard's own dialog units so the margins follow font and DPI changes.
!macro GRANARY_RECT HWND X Y W H
  System::Store S
  System::Call '*(i ${X}, i ${Y}, i ${W}, i ${H}) p .r9'
  System::Call 'user32::MapDialogRect(p $HWNDPARENT, p r9)'
  System::Call '*$9(i .r0, i .r1, i .r2, i .r3)'
  System::Free $9
  System::Call 'user32::SetWindowPos(p ${HWND}, p 0, i r0, i r1, i r2, i r3, i 20)'
  System::Store L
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
  ; MUI shows these again on page changes. Collapse the legacy separators.
  !insertmacro GRANARY_RECT $mui.Line.Standard 0 0 0 0
  !insertmacro GRANARY_RECT $mui.Line.FullWindow 0 0 0 0
  ; modern.exe has a third etched line directly below the header (1036).
  GetDlgItem $0 $HWNDPARENT 1036
  ShowWindow $0 ${SW_HIDE}
  !insertmacro GRANARY_RECT $mui.Branding.Text 0 0 0 0
  !insertmacro GRANARY_RECT $mui.Branding.Background 0 0 0 0
  !insertmacro GRANARY_RECT $mui.Header.Text 15 6 260 14
  !insertmacro GRANARY_RECT $mui.Header.SubText 15 22 260 14
  CreateFont $0 "Segoe UI" 13 600
  SendMessage $mui.Header.Text ${WM_SETFONT} $0 1
  !insertmacro GRANARY_RECT $mui.Button.Back 142 198 54 17
  !insertmacro GRANARY_RECT $mui.Button.Next 202 198 54 17
  !insertmacro GRANARY_RECT $mui.Button.Cancel 262 198 54 17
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
  !insertmacro GRANARY_RECT $mui.InstFilesPage.ProgressBar 0 16 300 4
  !insertmacro GRANARY_RECT $mui.InstFilesPage.ShowLogButton 0 30 68 17
  ; PBM_SETBARCOLOR and PBM_SETBKCOLOR require an unthemed progress control.
  System::Call 'uxtheme::SetWindowTheme(p $mui.InstFilesPage.ProgressBar, w "", w "")'
  SendMessage $mui.InstFilesPage.ProgressBar 0x0409 0 0xF0EEEE
  SendMessage $mui.InstFilesPage.ProgressBar 0x2001 0 0x393931
  SetCtlColors $mui.InstFilesPage.Log EEEEF0 202024
  !if "${PREFIX}" == ""
    ${If} $PassiveMode = 1
    ${AndIf} $UpdateMode = 1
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
  ${NSD_CreateIcon} 15u 18u 32u 32u ""
  Pop $0
  SetCtlColors $0 EEEEF0 141416
  ${NSD_SetIconFromInstaller} $0 $1
  ${NSD_CreateLabel} 15u 46u 290u 22u "${TITLE}"
  Pop $0
  CreateFont $1 "Segoe UI" 18 600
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
    ${NSD_CreateLabel} 15u 72u 290u 30u "Version ${VERSION}  ·  For this Windows account"
    Pop $0
    SetCtlColors $0 C0C0CB 141416
    Pop $0
  FunctionEnd
  Function GranaryFinish
    !insertmacro GRANARY_COVER Finish "Granary is ready"
    ShowWindow $mui.FinishPage.Run ${SW_HIDE}
    ShowWindow $mui.FinishPage.ShowReadme ${SW_HIDE}
    ${NSD_CreateCheckbox} 15u 76u 290u 16u "Open Granary"
    Pop $mui.FinishPage.Run
    ${NSD_CreateCheckbox} 15u 96u 290u 16u "Create a desktop shortcut"
    Pop $mui.FinishPage.ShowReadme
    ${NSD_Check} $mui.FinishPage.Run
    ${NSD_Check} $mui.FinishPage.ShowReadme
    !insertmacro GRANARY_OPTION $mui.FinishPage.Run
    !insertmacro GRANARY_OPTION $mui.FinishPage.ShowReadme
  FunctionEnd
  Function GranaryLicense
    Call GranaryPage
    !insertmacro MUI_HEADER_TEXT "License" "Granary is distributed under the GNU AGPL."
    ShowWindow $mui.LicensePage.TopText 0
    !insertmacro GRANARY_RECT $mui.LicensePage.LicenseText 0 0 300 104
    SendMessage $mui.LicensePage.Text ${WM_SETTEXT} 0 "STR:Select I agree to accept the license and continue."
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
