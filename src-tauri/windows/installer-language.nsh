; Tauri CLI 2.12.2 includes this after MUI2/FileFunc and invokes the macro
; after adding its languages. Keep this small override coupled to that contract.
; Interactive installers can change a previously saved (including English) choice.
; Passive updates, silent runs and uninstallers keep the saved language.
!ifmacrondef MUI_LANGDLL_DISPLAY
  !error "Orbit installer language hook requires the pinned Tauri MUI2 template."
!endif
!macroundef MUI_LANGDLL_DISPLAY
!macro MUI_LANGDLL_DISPLAY
  Push $R0
  Push $R1
  ReadRegStr $R0 "${MUI_LANGDLL_REGISTRY_ROOT}" "${MUI_LANGDLL_REGISTRY_KEY}" "${MUI_LANGDLL_REGISTRY_VALUENAME}"
  ${If} $R0 != ""
    StrCpy $LANGUAGE $R0
  ${EndIf}

  ; un.onInit reads its language before Tauri sets PassiveMode/UpdateMode,
  ; so inspect the command line here rather than those global variables.
  StrCpy $R1 0
  ClearErrors
  ${GetOptions} "$CMDLINE" "/P" $R0
  ${IfNot} ${Errors}
    StrCpy $R1 1
  ${EndIf}
  ClearErrors
  ${GetOptions} "$CMDLINE" "/UPDATE" $R0
  ${IfNot} ${Errors}
    StrCpy $R1 1
  ${EndIf}
  ${IfNot} ${Silent}
  ${AndIf} $R1 = 0
    LangDLL::LangDialog "安装语言 / Installer Language" "请选择语言 / Please select a language." AC ${MUI_LANGDLL_LANGUAGES_CP} ""
    Pop $R0
    ${If} $R0 == "cancel"
      Pop $R1
      Pop $R0
      Abort
    ${EndIf}
    StrCpy $LANGUAGE $R0
  ${EndIf}
  ClearErrors
  Pop $R1
  Pop $R0
!macroend
