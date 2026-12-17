; Instalador de Surf Rust (por usuario, sin permisos de administrador). Se compila con instalador/haz.sh
Unicode true
ManifestDPIAware true
!include "MUI2.nsh"
!include "FileFunc.nsh"
!define NOMBRE "Surf Rust"
!define CLAVE "Software\Microsoft\Windows\CurrentVersion\Uninstall\SurfRust"
!define CAP "Software\SurfRust\Capabilities"
Name "${NOMBRE}"
OutFile "${SALIDA}"
InstallDir "$LOCALAPPDATA\Programs\Surf Rust"
InstallDirRegKey HKCU "${CLAVE}" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${NOMBRE}"
VIAddVersionKey "FileDescription" "Instalador de ${NOMBRE}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "Apache-2.0 · no oficial, sin relación con Deta"

!define MUI_ICON "${ICONO}"
!define MUI_UNICON "${ICONO}"
!define MUI_WELCOMEFINISHPAGE_BITMAP "${LATERAL}"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP "${LATERAL}"
!define MUI_WELCOMEPAGE_TEXT "$(T_BIENVENIDA)"
!define MUI_FINISHPAGE_RUN "$INSTDIR\surf-rs.exe"
!define MUI_FINISHPAGE_RUN_TEXT "$(T_ABRIR)"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Spanish"
!insertmacro MUI_LANGUAGE "English"

LangString T_BIENVENIDA ${LANG_SPANISH} "Se instalará Surf Rust solo para tu usuario.$\r$\n$\r$\nTu Surf de siempre no se toca: puedes tener los dos a la vez. La primera vez que lo abras te ofrecerá copiar tu perfil.$\r$\n$\r$\nPulsa Siguiente para continuar."
LangString T_BIENVENIDA ${LANG_ENGLISH} "Surf Rust will be installed for your user only.$\r$\n$\r$\nYour existing Surf is left untouched: you can keep both. On first launch it will offer to copy your profile.$\r$\n$\r$\nClick Next to continue."
LangString T_ABRIR ${LANG_SPANISH} "Abrir Surf Rust"
LangString T_ABRIR ${LANG_ENGLISH} "Open Surf Rust"
LangString T_ABIERTO ${LANG_SPANISH} "Surf Rust está abierto. Ciérralo y pulsa Reintentar."
LangString T_ABIERTO ${LANG_ENGLISH} "Surf Rust is running. Close it and click Retry."
LangString T_WEBVIEW ${LANG_SPANISH} "Falta Microsoft Edge WebView2, el motor que usa para las páginas. Surf Rust se instalará, pero no abrirá webs hasta que lo instales desde la página de Microsoft."
LangString T_WEBVIEW ${LANG_ENGLISH} "Microsoft Edge WebView2, the engine used for web pages, is missing. Surf Rust will be installed, but it will not open web pages until you install it from Microsoft."
LangString T_DATOS ${LANG_SPANISH} "¿Borrar también tus datos de Surf Rust (pestañas, notas, sesiones y ajustes)?$\r$\n$\r$\nNo se pueden recuperar. Tu Surf de siempre no se ve afectado."
LangString T_DATOS ${LANG_ENGLISH} "Also delete your Surf Rust data (tabs, notes, sessions and settings)?$\r$\n$\r$\nThis cannot be undone. Your existing Surf is not affected."
LangString S_APP ${LANG_SPANISH} "Surf Rust (necesario)"
LangString S_APP ${LANG_ENGLISH} "Surf Rust (required)"
LangString S_ESC ${LANG_SPANISH} "Acceso directo en el escritorio"
LangString S_ESC ${LANG_ENGLISH} "Desktop shortcut"
LangString S_NAV ${LANG_SPANISH} "Poder elegirlo como navegador predeterminado"
LangString S_NAV ${LANG_ENGLISH} "Allow choosing it as default browser"
LangString D_NAV ${LANG_SPANISH} "Solo lo añade a la lista de Windows. No cambia tu navegador predeterminado."
LangString D_NAV ${LANG_ENGLISH} "Only adds it to the Windows list. Your default browser does not change."

!macro ESPERA_CIERRE
  ; Si el ejecutable está en uso no se puede abrir para escribir: se pide cerrarlo, nunca se cierra a la fuerza.
  ${If} ${FileExists} "$INSTDIR\surf-rs.exe"
    otra_vez:
    ClearErrors
    FileOpen $0 "$INSTDIR\surf-rs.exe" a
    ${If} ${Errors}
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(T_ABIERTO)" /SD IDCANCEL IDRETRY otra_vez
      SetErrorLevel 2
      Quit
    ${EndIf}
    FileClose $0
  ${EndIf}
!macroend

Section "$(S_APP)" SEC_APP
  SectionIn RO
  !insertmacro ESPERA_CIERRE
  SetOutPath "$INSTDIR"
  File "/oname=surf-rs.exe" "${EXE}"
  WriteUninstaller "$INSTDIR\desinstalar.exe"
  CreateShortcut "$SMPROGRAMS\Surf Rust.lnk" "$INSTDIR\surf-rs.exe"
  WriteRegStr HKCU "${CLAVE}" "DisplayName" "${NOMBRE}"
  WriteRegStr HKCU "${CLAVE}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${CLAVE}" "DisplayIcon" "$INSTDIR\surf-rs.exe"
  WriteRegStr HKCU "${CLAVE}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${CLAVE}" "UninstallString" '"$INSTDIR\desinstalar.exe"'
  WriteRegStr HKCU "${CLAVE}" "QuietUninstallString" '"$INSTDIR\desinstalar.exe" /S'
  WriteRegDWORD HKCU "${CLAVE}" "NoModify" 1
  WriteRegDWORD HKCU "${CLAVE}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${CLAVE}" "EstimatedSize" "$0"
  ; Motor web: solo se avisa si falta.
  ReadRegStr $0 HKLM "SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
  ${If} $0 == ""
    ReadRegStr $0 HKCU "Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
  ${EndIf}
  ${If} $0 == ""
    MessageBox MB_OK|MB_ICONINFORMATION "$(T_WEBVIEW)" /SD IDOK
  ${EndIf}
SectionEnd

Section "$(S_ESC)" SEC_ESC
  CreateShortcut "$DESKTOP\Surf Rust.lnk" "$INSTDIR\surf-rs.exe"
SectionEnd

Section /o "$(S_NAV)" SEC_NAV
  WriteRegStr HKCU "Software\Classes\SurfRustHTML" "" "Surf Rust"
  WriteRegStr HKCU "Software\Classes\SurfRustHTML\DefaultIcon" "" "$INSTDIR\surf-rs.exe,0"
  WriteRegStr HKCU "Software\Classes\SurfRustHTML\shell\open\command" "" '"$INSTDIR\surf-rs.exe" --single-argument %1'
  WriteRegStr HKCU "${CAP}" "ApplicationName" "${NOMBRE}"
  WriteRegStr HKCU "${CAP}" "ApplicationIcon" "$INSTDIR\surf-rs.exe,0"
  WriteRegStr HKCU "${CAP}" "ApplicationDescription" "Surf Rust"
  WriteRegStr HKCU "${CAP}\URLAssociations" "http" "SurfRustHTML"
  WriteRegStr HKCU "${CAP}\URLAssociations" "https" "SurfRustHTML"
  WriteRegStr HKCU "${CAP}\FileAssociations" ".html" "SurfRustHTML"
  WriteRegStr HKCU "${CAP}\FileAssociations" ".htm" "SurfRustHTML"
  WriteRegStr HKCU "${CAP}\FileAssociations" ".pdf" "SurfRustHTML"
  WriteRegStr HKCU "Software\RegisteredApplications" "Surf Rust" "${CAP}"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SEC_NAV} "$(D_NAV)"
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Function .onInit
  ; Idioma del sistema sin preguntar: español si lo es; si no, inglés.
  System::Call 'kernel32::GetUserDefaultUILanguage() i .r0'
  IntOp $0 $0 & 0x3ff
  ${If} $0 == 10
    StrCpy $LANGUAGE ${LANG_SPANISH}
  ${Else}
    StrCpy $LANGUAGE ${LANG_ENGLISH}
  ${EndIf}
FunctionEnd

Function un.onInit
  System::Call 'kernel32::GetUserDefaultUILanguage() i .r0'
  IntOp $0 $0 & 0x3ff
  ${If} $0 == 10
    StrCpy $LANGUAGE ${LANG_SPANISH}
  ${Else}
    StrCpy $LANGUAGE ${LANG_ENGLISH}
  ${EndIf}
FunctionEnd

Section "Uninstall"
  !insertmacro ESPERA_CIERRE
  Delete "$INSTDIR\surf-rs.exe"
  Delete "$INSTDIR\desinstalar.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Surf Rust.lnk"
  Delete "$DESKTOP\Surf Rust.lnk"
  DeleteRegKey HKCU "${CLAVE}"
  DeleteRegKey HKCU "Software\Classes\SurfRustHTML"
  DeleteRegKey HKCU "Software\SurfRust"
  DeleteRegValue HKCU "Software\RegisteredApplications" "Surf Rust"
  ; Los datos solo se borran si se dice que sí (por defecto y en silencio: no).
  ${If} ${FileExists} "$APPDATA\SurfRust\*.*"
    MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "$(T_DATOS)" /SD IDNO IDNO conservar
    RMDir /r "$APPDATA\SurfRust"
    conservar:
  ${EndIf}
SectionEnd
