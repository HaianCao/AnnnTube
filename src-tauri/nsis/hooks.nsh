Var AnnTubeVideoDir
Var AnnTubeHasManagedList
Var AnnTubeAppDataDir
Var AnnTubePromptMsg

!macro NSIS_HOOK_POSTINSTALL
  ; Versions up to 0.3.0 came with it. An update leaves the files it no longer
  ; brings, and this one takes 100 MB.
  Delete "$INSTDIR\binaries\ffprobe.exe"
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  StrCpy $AnnTubeVideoDir ""
  StrCpy $AnnTubeHasManagedList "0"
  StrCpy $AnnTubeAppDataDir "$APPDATA\com.annntube.desktop"
  Delete "$TEMP\annntube_managed_files.txt"

  ; In per-machine (All Users) mode, $APPDATA points to ProgramData while app data lives in user Roaming AppData
  ${IfNot} ${FileExists} "$AnnTubeAppDataDir\*.*"
    ${If} ${FileExists} "$PROFILE\AppData\Roaming\com.annntube.desktop\*.*"
      StrCpy $AnnTubeAppDataDir "$PROFILE\AppData\Roaming\com.annntube.desktop"
    ${EndIf}
  ${EndIf}

  ${If} ${FileExists} "$AnnTubeAppDataDir\managed_files.txt"
    CopyFiles /SILENT "$AnnTubeAppDataDir\managed_files.txt" "$TEMP\annntube_managed_files.txt"
    StrCpy $AnnTubeHasManagedList "1"
  ${EndIf}

  ${If} ${FileExists} "$AnnTubeAppDataDir\library_root.txt"
    FileOpen $0 "$AnnTubeAppDataDir\library_root.txt" r
    ${Unless} ${Errors}
      ; Skip 2-byte UTF-16LE BOM (0xFF 0xFE)
      FileSeek $0 2 SET
      FileReadUTF16LE $0 $1
      FileClose $0
      StrCpy $AnnTubeVideoDir $1
    ${EndUnless}
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; Never prompt or delete user videos during silent uninstalls or app updates.
  ; An installer that replaces an older version runs this uninstaller in place
  ; (`_?=`), from the install folder; a user's own uninstall runs a copy of it
  ; in the temporary folder.
  IfSilent annn_keep_managed
  ${If} $PassiveMode = 1
  ${OrIf} $UpdateMode = 1
  ${OrIf} $EXEDIR == $INSTDIR
    Goto annn_keep_managed
  ${EndIf}

  ${If} $AnnTubeHasManagedList == "1"
    ; LCID 1066 (0x042A) = Vietnamese
    ${If} $LANGUAGE == 1066
      StrCpy $AnnTubePromptMsg "Bạn có muốn xóa vĩnh viễn toàn bộ file video của AnnnTube (đã tải về, import và nén AV1 trên các thư mục thư viện) không?$\r$\n$\r$\nCẢNH BÁO: Các file video và phụ đề này sẽ bị xóa vĩnh viễn và không thể khôi phục. Chọn Không (No) để giữ lại toàn bộ video của bạn."
    ${Else}
      StrCpy $AnnTubePromptMsg "Do you also want to permanently delete all AnnnTube video files (downloaded, imported, and compressed across your library folders)?$\r$\n$\r$\nWARNING: These media files and subtitles will be permanently deleted and cannot be recovered. Choose No to keep your videos."
    ${EndIf}

    MessageBox MB_YESNO|MB_ICONEXCLAMATION|MB_DEFBUTTON2 \
      "$AnnTubePromptMsg" \
      /SD IDNO IDYES annn_delete_managed IDNO annn_keep_managed

    annn_delete_managed:
      ${If} ${FileExists} "$TEMP\annntube_managed_files.txt"
        FileOpen $0 "$TEMP\annntube_managed_files.txt" r
        IfErrors annn_done_managed_loop
        ; Skip 2-byte UTF-16LE BOM (0xFF 0xFE)
        FileSeek $0 2 SET
        annn_loop_managed_read:
          ClearErrors
          FileReadUTF16LE $0 $1
          IfErrors annn_close_managed_file
          ; Strip trailing CR/LF characters
          annn_strip_eol:
            StrLen $2 $1
            IntCmp $2 0 annn_check_del annn_check_del
            IntOp $3 $2 - 1
            StrCpy $4 $1 1 $3
            StrCmp $4 "$\n" annn_do_strip
            StrCmp $4 "$\r" annn_do_strip annn_check_del
          annn_do_strip:
            StrCpy $1 $1 $3
            Goto annn_strip_eol
          annn_check_del:
            StrCmp $1 "" annn_loop_managed_read
            Delete "$1"
            Goto annn_loop_managed_read
        annn_close_managed_file:
          FileClose $0
      annn_done_managed_loop:
      ${EndIf}

      ${If} $AnnTubeVideoDir != ""
      ${AndIf} ${FileExists} "$AnnTubeVideoDir\*.*"
        RMDir /r "$AnnTubeVideoDir\.annntube-work"
        ; Remove the library folder itself only if empty (safe against shared user folders)
        RMDir "$AnnTubeVideoDir"
      ${EndIf}
  ${ElseIf} $AnnTubeVideoDir != ""
    ; No managed media files exist — silently remove empty default folder if empty
    RMDir "$AnnTubeVideoDir"
  ${EndIf}

  annn_keep_managed:
  Delete "$TEMP\annntube_managed_files.txt"
!macroend
