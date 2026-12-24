; ReadFlow NSIS presentation theme. Presentation only: Tauri owns all install,
; update, WebView2, shortcut and uninstall behavior.
; Bitmap scaling macro and control repositioning pattern are adapted from
; yuxino/desktop-installer (MIT license) and localized for ReadFlow.
!ifndef READFLOW_INSTALLER_THEME
!define READFLOW_INSTALLER_THEME

SetFont /LANG=1033 "Segoe UI" 9
SetFont /LANG=2052 "Microsoft YaHei UI" 9
!define MUI_BGCOLOR "FFFFFF"
!define MUI_TEXTCOLOR "303038"
!define MUI_WELCOMEFINISHPAGE_BITMAP_STRETCH AspectFitHeight
!define MUI_INSTFILESPAGE_COLORS "303038 FFFFFF"

; Theme strings live in customLanguageFiles (loaded after MUI_LANGUAGE so that
; LANG_* constants exist); only runtime $(...) references appear here.
Caption "$(ReadFlowInstallerCaption)"
UninstallCaption "$(ReadFlowUninstallerCaption)"
!define MUI_WELCOMEPAGE_TITLE "$(ReadFlowWelcomeTitle)"
!define MUI_WELCOMEPAGE_TEXT "$(ReadFlowWelcomeText)"
!define MUI_FINISHPAGE_TITLE "$(ReadFlowFinishTitle)"
!define MUI_FINISHPAGE_TEXT "$(ReadFlowFinishText)"
!define MUI_FINISHPAGE_TEXT_LARGE
!define MUI_FINISHPAGE_RUN_TEXT "$(ReadFlowRunText)"

; Render the 4x sidebar once at the native control's pixel size. GDI+ provides
; filtered sampling; MUI owns the returned HBITMAP and frees it on page destroy.
!macroundef MUI_INTERNAL_FULLWINDOW_LOADWIZARDIMAGE
!macro MUI_INTERNAL_FULLWINDOW_LOADWIZARDIMAGE _un _hwndImg _ImgPath _RetImgHandle
  System::Store "S"
  StrCpy $0 ${_hwndImg}
  StrCpy $1 "${_ImgPath}"
  StrCpy $2 0
  StrCpy $3 0
  StrCpy $4 0
  StrCpy $5 0
  StrCpy $6 0
  StrCpy $R9 0
  StrCpy $8 1

  System::Call '*(i 0, i 0, i 0, i 0) p.r7'
  ${If} $7 P<> 0
    System::Call 'user32::GetClientRect(p r0, p r7) i.r8'
    ${If} $8 <> 0
      System::Call '*$7(i, i, i .R0, i .R1)'
    ${Else}
      StrCpy $R0 0
      StrCpy $R1 0
    ${EndIf}
    System::Free $7
  ${Else}
    StrCpy $R0 0
    StrCpy $R1 0
  ${EndIf}

  ${If} $R0 > 0
  ${AndIf} $R1 > 0
  ${AndIf} $R0 <= 4096
  ${AndIf} $R1 <= 8192
    System::Call 'kernel32::LoadLibraryW(w "$SYSDIR\gdiplus.dll") p.R9'
    ${If} $R9 P<> 0
      !if ${NSIS_PTR_SIZE} > 4
        System::Call '*(i 1, i 0, p 0, i 0, i 1) p.r7'
      !else
        System::Call '*(i 1, p 0, i 0, i 1) p.r7'
      !endif
      ${If} $7 P<> 0
        System::Call 'gdiplus::GdiplusStartup(*p .r2, p r7, p 0) i.r8'
        System::Free $7
      ${Else}
        StrCpy $8 1
      ${EndIf}
      ${If} $8 = 0
        System::Call 'gdiplus::GdipCreateBitmapFromFile(w r1, *p .r3) i.r8'
      ${EndIf}
      ${If} $8 = 0
        System::Call 'gdiplus::GdipGetImageWidth(p r3, *i .R2) i.r8'
      ${EndIf}
      ${If} $8 = 0
        System::Call 'gdiplus::GdipGetImageHeight(p r3, *i .R3) i.r8'
      ${EndIf}
      ${If} $8 = 0
      ${AndIf} $R2 > 0
      ${AndIf} $R3 > 0
        StrCpy $R4 $R0
        System::Call 'kernel32::MulDiv(i $R0, i $R3, i $R2) i.R5'
        ${If} $R5 > $R1
          StrCpy $R5 $R1
          System::Call 'kernel32::MulDiv(i $R1, i $R2, i $R3) i.R4'
        ${EndIf}
        IntOp $R6 $R0 - $R4
        IntOp $R6 $R6 / 2
        IntOp $R7 $R1 - $R5
        IntOp $R7 $R7 / 2
        ${If} $R4 > 0
        ${AndIf} $R5 > 0
          System::Call 'gdiplus::GdipCreateBitmapFromScan0(i $R0, i $R1, i 0, i 0x21808, p 0, *p .r4) i.r8'
          ${If} $8 = 0
            System::Call 'gdiplus::GdipGetImageGraphicsContext(p r4, *p .r5) i.r8'
          ${EndIf}
          ${If} $8 = 0
            System::Call 'gdiplus::GdipGraphicsClear(p r5, i 0xFFFFFFFF) i.r8'
          ${EndIf}
          ${If} $8 = 0
            System::Call 'gdiplus::GdipSetInterpolationMode(p r5, i 7) i.r8'
          ${EndIf}
          ${If} $8 = 0
            System::Call 'gdiplus::GdipSetPixelOffsetMode(p r5, i 4) i.r8'
          ${EndIf}
          ${If} $8 = 0
            System::Call 'gdiplus::GdipDrawImageRectRectI(p r5, p r3, i $R6, i $R7, i $R4, i $R5, i 0, i 0, i $R2, i $R3, i 2, p 0, p 0, p 0) i.r8'
          ${EndIf}
          ${If} $5 P<> 0
            System::Call 'gdiplus::GdipDeleteGraphics(p r5)'
            StrCpy $5 0
          ${EndIf}
          ${If} $8 = 0
            System::Call 'gdiplus::GdipCreateHBITMAPFromBitmap(p r4, *p .r6, i 0xFFFFFFFF) i.r8'
            ${If} $8 <> 0
            ${AndIf} $6 P<> 0
              System::Call 'gdi32::DeleteObject(p r6)'
              StrCpy $6 0
            ${EndIf}
          ${EndIf}
        ${EndIf}
      ${EndIf}
    ${EndIf}
  ${EndIf}

  ${If} $5 P<> 0
    System::Call 'gdiplus::GdipDeleteGraphics(p r5)'
  ${EndIf}
  ${If} $4 P<> 0
    System::Call 'gdiplus::GdipDisposeImage(p r4)'
  ${EndIf}
  ${If} $3 P<> 0
    System::Call 'gdiplus::GdipDisposeImage(p r3)'
  ${EndIf}
  ${If} $2 P<> 0
    System::Call 'gdiplus::GdiplusShutdown(p r2)'
  ${EndIf}
  ${If} $R9 P<> 0
    System::Call 'kernel32::FreeLibrary(p $R9)'
  ${EndIf}

  ${If} $6 P<> 0
    SendMessage $0 ${STM_SETIMAGE} ${IMAGE_BITMAP} $6 $9
    ${If} $9 P<> 0
    ${AndIf} $9 P<> $6
      System::Call 'gdi32::DeleteObject(p r9)'
    ${EndIf}
    SendMessage $0 ${STM_GETIMAGE} ${IMAGE_BITMAP} 0 $9
    ${If} $9 P<> $6
      System::Call 'gdi32::DeleteObject(p r6)'
      StrCpy $6 $9
    ${EndIf}
  ${EndIf}
  StrCpy ${_RetImgHandle} $6
  System::Store "L"

  ${If} ${_RetImgHandle} P= 0
    !insertmacro MUI_LOADANDASPECTSTRETCHIMAGETOCONTROLHEIGHT ${_hwndImg} "${_ImgPath}" Auto "${_RetImgHandle}"
  ${EndIf}
!macroend

; Reposition native MUI2 controls using the main dialog's dialog-unit metrics.
; SWP_NOZORDER | SWP_NOACTIVATE preserves focus, tab order and handlers.
!macro ReadFlowMoveControl HANDLE X Y WIDTH HEIGHT
  Push $0
  Push $1
  Push $2
  Push $3
  Push $4
  System::Call '*(i ${X}, i ${Y}, i ${WIDTH}, i ${HEIGHT}) p.r0'
  System::Call 'user32::MapDialogRect(p $HWNDPARENT, p r0)'
  System::Call '*$0(i .r1, i .r2, i .r3, i .r4)'
  System::Free $0
  System::Call 'user32::SetWindowPos(p ${HANDLE}, p 0, i r1, i r2, i r3, i r4, i 0x14)'
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Pop $0
!macroend

!macroundef MUI_PAGE_WELCOME
!macro MUI_PAGE_WELCOME
  !verbose push
  !verbose ${MUI_VERBOSE}
  !ifdef MUI_PAGE_CUSTOMFUNCTION_SHOW
    !define READFLOW_WELCOME_PREVIOUS_SHOW "${MUI_PAGE_CUSTOMFUNCTION_SHOW}"
    !undef MUI_PAGE_CUSTOMFUNCTION_SHOW
  !endif
  !define MUI_PAGE_CUSTOMFUNCTION_SHOW ReadFlowWelcomeLayout
  !insertmacro MUI_PAGE_INIT
  !insertmacro MUI_PAGEDECLARATION_WELCOME
  Function ReadFlowWelcomeLayout
    !ifdef READFLOW_WELCOME_PREVIOUS_SHOW
      Call "${READFLOW_WELCOME_PREVIOUS_SHOW}"
      !undef READFLOW_WELCOME_PREVIOUS_SHOW
    !endif
    !insertmacro ReadFlowMoveControl $mui.WelcomePage.Title 120 24 195 28
    !insertmacro ReadFlowMoveControl $mui.WelcomePage.Text 120 64 195 105
  FunctionEnd
  !verbose pop
!macroend

!macroundef MUI_PAGE_FINISH
!macro MUI_PAGE_FINISH
  !verbose push
  !verbose ${MUI_VERBOSE}
  !ifdef MUI_PAGE_CUSTOMFUNCTION_SHOW
    !define READFLOW_FINISH_PREVIOUS_SHOW "${MUI_PAGE_CUSTOMFUNCTION_SHOW}"
    !undef MUI_PAGE_CUSTOMFUNCTION_SHOW
  !endif
  !ifdef MUI_FINISHPAGE_RUN
    !define READFLOW_LAYOUT_RUN
  !endif
  !ifdef MUI_FINISHPAGE_SHOWREADME
    !define READFLOW_LAYOUT_SHORTCUT
  !endif
  !define MUI_PAGE_CUSTOMFUNCTION_SHOW ReadFlowFinishLayout
  !insertmacro MUI_PAGE_INIT
  !insertmacro MUI_PAGEDECLARATION_FINISH
  Function ReadFlowFinishLayout
    !ifdef READFLOW_FINISH_PREVIOUS_SHOW
      Call "${READFLOW_FINISH_PREVIOUS_SHOW}"
      !undef READFLOW_FINISH_PREVIOUS_SHOW
    !endif
    IfRebootFlag readflow_finish_native
    !insertmacro ReadFlowMoveControl $mui.FinishPage.Title 120 24 195 28
    !insertmacro ReadFlowMoveControl $mui.FinishPage.Text 120 64 195 42
    !ifdef READFLOW_LAYOUT_RUN
      !insertmacro ReadFlowMoveControl $mui.FinishPage.Run 120 116 195 12
      !undef READFLOW_LAYOUT_RUN
    !endif
    !ifdef READFLOW_LAYOUT_SHORTCUT
      !insertmacro ReadFlowMoveControl $mui.FinishPage.ShowReadme 120 134 195 12
      !undef READFLOW_LAYOUT_SHORTCUT
    !endif
    readflow_finish_native:
  FunctionEnd
  !verbose pop
!macroend

!endif
