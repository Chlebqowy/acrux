const
  EnvironmentKey = 'Environment';
  InstallerKey = 'Software\Chlebqowy\AcruxAI.Meissa';

function PathEntryIndex(var Entries: TArrayOfString; const Directory: String): Integer;
var
  I: Integer;
begin
  Result := -1;
  for I := 0 to GetArrayLength(Entries) - 1 do
    if CompareText(RemoveBackslashUnlessRoot(Trim(RemoveQuotes(Trim(Entries[I])))), Directory) = 0 then
    begin
      Result := I;
      Exit;
    end;
end;

// A running program can't be overwritten, only renamed. Earlier ones go once they have exited.
procedure MoveRunningProgram;
var
  Exe, Old: String;
  I: Integer;
begin
  Exe := ExpandConstant('{app}\acrux-ai.exe');
  DelTree(ExpandConstant('{app}\*.old'), False, True, False);
  if not FileExists(Exe) then
    Exit;
  I := 0;
  repeat
    I := I + 1;
    Old := Exe + '.' + IntToStr(I) + '.old';
  until not FileExists(Old);
  if not RenameFile(Exe, Old) then
    Log('Could not rename the running program.');
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Directory, UserPath, PreviousEntry: String;
  Entries: TArrayOfString;
begin
  if CurStep = ssInstall then
    MoveRunningProgram;
  if CurStep <> ssPostInstall then
    Exit;
  Directory := RemoveBackslashUnlessRoot(ExpandConstant('{app}'));
  UserPath := '';
  RegQueryStringValue(HKCU, EnvironmentKey, 'Path', UserPath);
  Entries := StringSplit(UserPath, [';'], stAll);
  if PathEntryIndex(Entries, Directory) >= 0 then
    Exit;
  PreviousEntry := '';
  RegQueryStringValue(HKCU, InstallerKey, 'PathEntry', PreviousEntry);
  if not RegWriteStringValue(HKCU, InstallerKey, 'PathEntry', Directory) then
    RaiseException('Could not record the installer PATH entry.');
  if (UserPath <> '') and (Copy(UserPath, Length(UserPath), 1) <> ';') then
    UserPath := UserPath + ';';
  if not RegWriteExpandStringValue(HKCU, EnvironmentKey, 'Path', UserPath + Directory) then
  begin
    if PreviousEntry = '' then
      RegDeleteValue(HKCU, InstallerKey, 'PathEntry')
    else
      RegWriteStringValue(HKCU, InstallerKey, 'PathEntry', PreviousEntry);
    RaiseException('Could not add Acrux AI to your PATH.');
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Directory, UserPath: String;
  Entries: TArrayOfString;
  Index, I: Integer;
begin
  if CurUninstallStep <> usPostUninstall then
    Exit;
  Directory := RemoveBackslashUnlessRoot(ExpandConstant('{app}'));
  if not RegQueryStringValue(HKCU, InstallerKey, 'PathEntry', UserPath) then
    Exit;
  if CompareText(Directory, UserPath) <> 0 then
    Exit;
  if RegQueryStringValue(HKCU, EnvironmentKey, 'Path', UserPath) then
  begin
    Entries := StringSplit(UserPath, [';'], stAll);
    Index := PathEntryIndex(Entries, Directory);
    if Index >= 0 then
    begin
      for I := Index to GetArrayLength(Entries) - 2 do
        Entries[I] := Entries[I + 1];
      SetArrayLength(Entries, GetArrayLength(Entries) - 1);
      if not RegWriteExpandStringValue(HKCU, EnvironmentKey, 'Path', StringJoin(';', Entries)) then
      begin
        Log('Could not remove the installer PATH entry.');
        Exit;
      end;
    end;
  end;
  RegDeleteValue(HKCU, InstallerKey, 'PathEntry');
  RegDeleteKeyIfEmpty(HKCU, InstallerKey);
end;
