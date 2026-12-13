; Compile-only fixture for the pinned Tauri template's language hook contract.
; Set ORBIT_INSTALLER_LANGUAGE_OUTFILE to a private test output path.
Unicode true
!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "${__FILEDIR__}/../../src-tauri/windows/installer-language.nsh"

!ifndef ORBIT_INSTALLER_LANGUAGE_OUTFILE
  !error "Set ORBIT_INSTALLER_LANGUAGE_OUTFILE to a private test output path."
!endif
Name "Orbit installer language fixture"
OutFile "${ORBIT_INSTALLER_LANGUAGE_OUTFILE}"
RequestExecutionLevel user
Var PassiveMode
Var UpdateMode
!define MUI_LANGDLL_REGISTRY_ROOT "HKCU"
!define MUI_LANGDLL_REGISTRY_KEY "Software\OrbitInstallerLanguageFixture"
!define MUI_LANGDLL_REGISTRY_VALUENAME "Installer Language"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "TradChinese"

Function .onInit
  ${GetOptions} "$CMDLINE" "/P" $PassiveMode
  ${GetOptions} "$CMDLINE" "/UPDATE" $UpdateMode
  !insertmacro MUI_LANGDLL_DISPLAY
FunctionEnd
Function un.onInit
  !insertmacro MUI_UNGETLANGUAGE
  ${GetOptions} "$CMDLINE" "/P" $PassiveMode
  ${GetOptions} "$CMDLINE" "/UPDATE" $UpdateMode
FunctionEnd
Section
  WriteUninstaller "$TEMP\OrbitInstallerLanguageFixture-uninstall.exe"
SectionEnd
Section "Uninstall"
SectionEnd
