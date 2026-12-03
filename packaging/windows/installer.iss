[Setup]
AppId={{91903B58-A90A-414D-BF4D-1B69990238F1}
AppName=Nanobug
AppVersion={#AppVersion}
AppPublisher=Nanobug
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=admin
PrivilegesRequiredOverridesAllowed=commandline
DefaultDirName={commonpf32}\Nanobug
DefaultGroupName=Nanobug
DisableProgramGroupPage=yes
UninstallDisplayIcon={app}\Nanobug.exe
SetupIconFile=..\..\assets\nanobug.ico
Compression=lzma2
SolidCompression=yes

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "zhcn"; MessagesFile: "ChineseSimplified.isl"

[Files]
Source: "{#PayloadDir}\Nanobug.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PayloadDir}\nanobug-plugin-runtime.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PayloadDir}\THIRD-PARTY-NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "nanobug.installed"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Nanobug"; Filename: "{app}\Nanobug.exe"; WorkingDir: "{app}"

[Dirs]
; User histories outlive upgrades and uninstall, and never grant write access to program files.
Name: "{app}\data"; Flags: uninsneveruninstall
Name: "{app}\data\history"; Flags: uninsneveruninstall

[CustomMessages]
en.HistoryPermissionError=Could not prepare private local history storage. Setup has not enabled shared write access to the program directory.
zhcn.HistoryPermissionError=无法建立私有文件历史目录。安装程序未开放程序目录的共享写入权限。

[Code]
function HistoryConvertDescriptor(Text: String; Revision: Cardinal; var Descriptor: THandle; Size: THandle): BOOL;
  external 'ConvertStringSecurityDescriptorToSecurityDescriptorW@advapi32.dll stdcall setuponly';
function HistoryDescriptorDacl(Descriptor: THandle; var Present: BOOL; var Dacl: THandle; var Defaulted: BOOL): BOOL;
  external 'GetSecurityDescriptorDacl@advapi32.dll stdcall setuponly';
function HistorySetSecurity(Name: String; ObjectType, Information: Cardinal; Owner, Group, Dacl, Sacl: THandle): Cardinal;
  external 'SetNamedSecurityInfoW@advapi32.dll stdcall setuponly';
function HistoryFree(Memory: THandle): THandle;
  external 'LocalFree@kernel32.dll stdcall setuponly';
function HistoryAttributes(Name: String): Cardinal;
  external 'GetFileAttributesW@kernel32.dll stdcall setuponly';

{ Refuse junctions before an elevated installation changes any data directory permissions. }
procedure VerifyHistoryDirectory(Name: String);
var
  Attributes: Cardinal;
begin
  Attributes := HistoryAttributes(Name);
  if (Attributes = $FFFFFFFF) or ((Attributes and $10) = 0) or ((Attributes and $400) <> 0) then
    RaiseException(ExpandConstant('{cm:HistoryPermissionError}'));
end;

{ Users can only create an account subdirectory, traverse the root and query its attributes.
  Runtime creates the SID child atomically with a protected current-user/SYSTEM/admin DACL. }
procedure PrepareHistoryRoot;
var
  Descriptor, Dacl: THandle;
  Present, Defaulted: BOOL;
  Status: Cardinal;
  Name: String;
begin
  Name := ExpandConstant('{app}\data\history');
  VerifyHistoryDirectory(ExpandConstant('{app}\data'));
  VerifyHistoryDirectory(Name);
  Descriptor := 0;
  if not HistoryConvertDescriptor('D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;;0x001000a4;;;BU)', 1, Descriptor, 0) then
    RaiseException(ExpandConstant('{cm:HistoryPermissionError}'));
  try
    if not HistoryDescriptorDacl(Descriptor, Present, Dacl, Defaulted) then
      RaiseException(ExpandConstant('{cm:HistoryPermissionError}'));
    if not Present then
      RaiseException(ExpandConstant('{cm:HistoryPermissionError}'));
    if Dacl = 0 then
      RaiseException(ExpandConstant('{cm:HistoryPermissionError}'));
    Status := HistorySetSecurity(Name, 1, $80000004, 0, 0, Dacl, 0);
    if Status <> 0 then
      RaiseException(ExpandConstant('{cm:HistoryPermissionError}') + ' (' + IntToStr(Status) + ')');
  finally
    HistoryFree(Descriptor);
  end;
end;

{ Apply the constrained root policy after Setup created its directory entries. }
procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    PrepareHistoryRoot;
end;
