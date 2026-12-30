# Build the optional third-party filter in isolation. No installed ProxiFyre
# files are modified. The upstream build and this adaptation are AGPL-3.0.
[CmdletBinding()]
param(
    [string]$Work = (Join-Path $env:LOCALAPPDATA 'Slyne-Build\wsl-filter-2.11.0'),
    [string]$MSBuild,
    [string]$SourceArchive
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
if (!$MSBuild) {
    $vswhere = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Microsoft Visual Studio\Installer\vswhere.exe'
    $find = @('-latest', '-requires', 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64', '-find', 'MSBuild\Current\Bin\amd64\MSBuild.exe')
    $MSBuild = & $vswhere @find | Select-Object -First 1
    if (!$MSBuild) { $MSBuild = & $vswhere -products '*' @find | Select-Object -First 1 }
}
if (!$MSBuild) { throw 'Install Visual Studio C++/CLI, MSVC v143, and the .NET Framework 4.7.2 targeting pack.' }
New-Item -ItemType Directory -Force -Path $Work | Out-Null
$Work = (Resolve-Path -LiteralPath $Work).Path
$cache = Join-Path $Work 'archives'
New-Item -ItemType Directory -Force -Path $cache | Out-Null
function Get-FilterSource([string]$Name,[string]$Uri,[string]$Digest) {
    $path = Join-Path $cache $Name
    if (!(Test-Path -LiteralPath $path) -or (Get-FileHash -LiteralPath $path).Hash -ne $Digest) {
        $local = Join-Path $PSScriptRoot "archives\$Name"
        if (Test-Path -LiteralPath $local) {
            Copy-Item -LiteralPath $local -Destination $path
        } else {
            Invoke-WebRequest -Uri $Uri -OutFile $path -TimeoutSec 240 -MaximumRetryCount 2
        }
    }
    if ((Get-FileHash -LiteralPath $path).Hash -ne $Digest) {throw "Digest mismatch: $Name"}
}
Get-FilterSource 'proxy.tgz' 'https://codeload.github.com/wiresock/proxifyre/tar.gz/5c30454b7d9b26ff4e9beae2d22da89ab7354149' '022E61A9D43CEC2C01E515EC7F846D18CFFFF199A8236128AAB7C03828BA034D'
Get-FilterSource 'ndis.tgz' 'https://codeload.github.com/wiresock/ndisapi/tar.gz/fc03ee7b42775cf3b109edd71d291fde0577c8ae' '7FBD9521A8F7DCD6DF67F68232E0E1B67DD06FD4746213CE04E0CCEA9B84B0C1'
Get-FilterSource 'gsl.tgz' 'https://codeload.github.com/microsoft/GSL/tar.gz/refs/tags/v4.2.0' '2C717545A073649126CB99EBD493FA2AE23120077968795D2C69CBAB821E4AC6'
Get-FilterSource 'boost.nupkg' 'https://api.nuget.org/v3-flatcontainer/boost/1.87.0/boost.1.87.0.nupkg' 'B1AC363EAB8223E8331E6BACB0D6BFAA40FA81A3D4A77878FD69DB9608112D78'

function Expand-FilterSource([string]$Name,[string]$Folder) {
    New-Item -ItemType Directory -Force -Path $Folder | Out-Null
    & tar.exe -xf (Join-Path $cache $Name) -C $Folder --strip-components=1 '--exclude=*test*' '--exclude=*Test*'
    if ($LASTEXITCODE) { throw "Cannot unpack $Name" }
}
Expand-FilterSource 'proxy.tgz' "$Work\proxy"
Expand-FilterSource 'ndis.tgz' "$Work\proxy\external\ndisapi"
Expand-FilterSource 'gsl.tgz' "$Work\gsl"
if (!(Test-Path "$Work\boost-ready")) {
    New-Item -ItemType Directory -Force -Path "$Work\boost" | Out-Null
    & tar.exe -xf "$cache\boost.nupkg" -C "$Work\boost" lib/native/include
    if ($LASTEXITCODE) { throw 'Cannot unpack Boost' }
    Set-Content "$Work\boost-ready" '1.87.0'
}

# Minimal C ABI binding in the upstream owner lookup. Never match a generic dllhost.exe.
$header = Join-Path $Work 'proxy\netlib\src\iphelper\process_lookup.h'
$content = [IO.File]::ReadAllText($header)
$anchor = 'this->name = to_upper(this->name);'
if (!$content.Contains($anchor)) { throw 'Unexpected upstream owner lookup' }
$binding = @'
this->name = to_upper(this->name);
            // Slyne modification, 2026-12-30. Isolate the Windows WSL device host.
            if (resolved && this->name == L"DLLHOST.EXE" && GetEnvironmentVariableW(L"SLYNE_WSL_HOST", nullptr, 0) && slyne_wsl_owner(id))
                this->name = L"SLYNE:WSL";
'@
$content = 'extern "C" int slyne_wsl_owner(unsigned long);' + [Environment]::NewLine + $content.Replace($anchor,$binding)
[IO.File]::WriteAllText($header,$content)

# In the engine's documented interactive user mode, reuse the upstream
# generation-checked process lookups without starting a kernel ETW session.
$tracker = Join-Path $Work 'proxy\netlib\src\iphelper\process_tree_tracker.h'
$content = [IO.File]::ReadAllText($tracker)
function Set-TrackerSource([string]$Before, [string]$After) {
    if ($script:content.Split([string[]]@($Before),[System.StringSplitOptions]::None).Count -ne 2) { throw "Unexpected process tracker: $Before" }
    $script:content = $script:content.Replace($Before, $After)
}
Set-TrackerSource 'bool started_{ false };' @'
bool started_{ false };
        // Slyne modification, 2026-12-30. On-demand lookups only in limited mode.
        const bool on_demand_ = GetEnvironmentVariableW(L"SLYNE_LIVE_PARENTS", nullptr, 0) > 0;
'@
Set-TrackerSource 'if (!acquire_instance_guard())' @'
if (on_demand_)
            {
                NETLIB_LOG(log_level::info, "Slyne live parent lookup enabled");
                return true;
            }
            if (!acquire_instance_guard())
'@
Set-TrackerSource 'const bool live_session = running();' 'const bool live_session = on_demand_ || running();'
Set-TrackerSource 'tree_.record_start(record, process_tree::clock::now());' @'
if (on_demand_ && tree_.size() >= 4096)
                    tree_.clear();
                tree_.record_start(record, process_tree::clock::now());
'@
Set-TrackerSource 'if (memo_.size() >= memo_limit)' @'
if (on_demand_ && memo_.size() >= 2048)
                memo_.clear();
            if (memo_.size() >= memo_limit)
'@
[IO.File]::WriteAllText($tracker,$content)

$prevCL = $env:CL
$prevLink = $env:LINK
try {
    & rustc --edition=2024 --crate-name wsl_owner --crate-type staticlib -C opt-level=s "$PSScriptRoot\bridge.rs" -o "$Work\wsl_owner.lib"
    if ($LASTEXITCODE) {throw 'Unable to build the Rust WSL identity check'}
    $env:CL = '/I"'+$Work+'\gsl\include" /I"'+$Work+'\boost\lib\native\include"'
    $env:LINK = '"'+$Work+'\wsl_owner.lib" kernel32.lib ntdll.lib userenv.lib ws2_32.lib dbghelp.lib synchronization.lib'
    foreach ($proj in 'ndisapi.lib\ndisapilib.vcxproj','socksify\socksify.vcxproj') {
        & $MSBuild "$Work\proxy\$proj" /p:Configuration=Release /p:Platform=x64 "/p:SolutionDir=$Work\proxy\" /verbosity:minimal /nologo
        if ($LASTEXITCODE) {throw "Cannot build $proj"}
    }
} finally {
    $env:CL = $prevCL
    $env:LINK = $prevLink
}
Copy-Item -LiteralPath "$Work\proxy\bin\dll\x64\Release\socksify.dll" -Destination "$Work\Slyne.WslFilter.dll" -Force
Copy-Item -LiteralPath "$Work\proxy\LICENSE" -Destination "$Work\ProxiFyre-LICENSE.txt" -Force
if ($SourceArchive) {
    $src = Join-Path $Work 'source'
    New-Item -ItemType Directory -Force -Path "$src\packaging\wsl-filter\archives","$src\src" | Out-Null
    Copy-Item -LiteralPath "$root\src\wsl_owner.rs" -Destination "$src\src" -Force
    Copy-Item -LiteralPath "$PSScriptRoot\bridge.rs","$PSScriptRoot\build.ps1","$PSScriptRoot\NOTICE.txt" -Destination "$src\packaging\wsl-filter" -Force
    Copy-Item -LiteralPath "$Work\ProxiFyre-LICENSE.txt" -Destination $src -Force
    foreach ($file in 'proxy.tgz','ndis.tgz','gsl.tgz','boost.nupkg') {
        Copy-Item -LiteralPath "$cache\$file" -Destination "$src\packaging\wsl-filter\archives" -Force
    }
    & tar.exe -a -cf $SourceArchive -C $src .
    if ($LASTEXITCODE) {throw 'Could not bundle the corresponding source'}
}
