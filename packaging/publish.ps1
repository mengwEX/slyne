# Build the Windows stable channel. Only -Publish can create a GitHub Release.
[CmdletBinding()]
param(
    [switch]$Publish,
    [string]$Wix = (Join-Path $PSScriptRoot '..\.wix\wix.exe'),
    [string]$FilterBuild = (Join-Path $env:LOCALAPPDATA 'Slyne-Build\wsl-filter-2.11.0'),
    [ValidatePattern('^[A-Fa-f0-9]{40}$')]
    [string]$SigningThumbprint,
    [string]$SignTool = 'signtool.exe',
    [string]$Notes = 'Windows x64. Install the MSI or extract the portable archive. Slyne can download missing engines from their official release pages.'
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Add-ReleaseSignature([string]$File) {
    & $SignTool sign /sha1 $SigningThumbprint /fd SHA256 /tr 'http://timestamp.digicert.com' /td SHA256 $File
    if ($LASTEXITCODE) { throw "Authenticode signing failed for $File" }
    & $SignTool verify /pa /tw $File
    if ($LASTEXITCODE) { throw "Authenticode verification failed for $File" }
}

$releasePayload = $null
Push-Location (Join-Path $PSScriptRoot '..')
try {
    if (-not (Test-Path -LiteralPath $Wix -PathType Leaf)) { throw 'Install WiX with dotnet tool install --tool-path .wix wix --version 5.0.2' }
    $metadata = cargo metadata --locked --no-deps --format-version 1
    if ($LASTEXITCODE) { throw 'Could not read Cargo metadata' }
    $core = $metadata | ConvertFrom-Json
    $version = $core.packages[0].version
    $desktopMetadata = cargo metadata --manifest-path desktop/Cargo.toml --locked --no-deps --format-version 1
    if ($LASTEXITCODE) { throw 'Could not read desktop Cargo metadata' }
    $desktop = $desktopMetadata | ConvertFrom-Json
    if ($desktop.packages[0].version -ne $version) { throw 'The desktop and proxy versions must match' }
    if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Use a three-part stable version' }
    $tag = "v$version"
    $repo = 'https://api.github.com/repos/mengwEX/slyne'
    $name = "slyne-$version-windows-x64"
    $msi = Join-Path $PWD "dist/$name.msi"
    $zip = Join-Path $PWD "dist/$name-portable.zip"
    if ($Publish) {
        if (-not $env:GH_TOKEN) { throw 'Set GH_TOKEN for this process with Contents write access to mengwEX/slyne' }
        $api = @{
            Headers = @{ Authorization = "Bearer $env:GH_TOKEN"; Accept = 'application/vnd.github+json'; 'User-Agent' = 'Slyne-Publish' }
            MaximumRedirection = 0
            TimeoutSec = 180
        }
        $changes = git status --porcelain
        if ($LASTEXITCODE -or $changes) { throw 'Publish from a clean checkout' }
        $commit = git rev-parse HEAD
        if ($LASTEXITCODE -or !$commit) { throw 'Could not resolve HEAD' }
        $head = Invoke-RestMethod @api -Uri "$repo/commits/main"
        if ($head.sha -ne $commit) { throw 'Publish from the current main commit only' }
        $releases = Invoke-RestMethod @api -Uri "$repo/releases?per_page=100"
        foreach ($release in $releases) {
            if ($release.tag_name -eq $tag) { throw "Release or draft $tag already exists. Review it in GitHub before continuing." }
            if (!$release.draft -and !$release.prerelease -and $release.tag_name -match '^v(\d+\.\d+\.\d+)$' -and
                [version]$Matches[1] -ge [version]$version) { throw 'Increment the package version before publishing' }
        }
        $existing = Invoke-RestMethod @api -Uri "$repo/git/matching-refs/tags/$tag"
        if ($existing | Where-Object { $_.ref -eq "refs/tags/$tag" }) { throw "Tag $tag already exists" }
    }

    cargo build --locked --release
    if ($LASTEXITCODE) { throw 'Rust build failed' }
    cargo build --manifest-path desktop/Cargo.toml --locked --release --features stable
    if ($LASTEXITCODE) { throw 'Desktop build failed' }
    New-Item -ItemType Directory -Force dist | Out-Null
    $sources = Join-Path $PWD 'dist/wsl-filter-source.zip'
    & "$PSScriptRoot\wsl-filter\build.ps1" -Work $FilterBuild -SourceArchive $sources
    $releasePayload = New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ("slyne-release-" + [Guid]::NewGuid()))
    $exe = Join-Path $releasePayload.FullName 'slyne.exe'
    $ui = Join-Path $releasePayload.FullName 'Slyne.Desktop.exe'
    $filter = Join-Path $releasePayload.FullName 'Slyne.WslFilter.dll'
    $license = Join-Path $releasePayload.FullName 'ProxiFyre-LICENSE.txt'
    $notice = Join-Path $releasePayload.FullName 'WSL-FILTER-NOTICE.txt'
    Copy-Item -LiteralPath "$FilterBuild\Slyne.WslFilter.dll" -Destination $filter
    Copy-Item -LiteralPath "$FilterBuild\ProxiFyre-LICENSE.txt" -Destination $license
    Copy-Item -LiteralPath "$PSScriptRoot\wsl-filter\NOTICE.txt" -Destination $notice
    Copy-Item -LiteralPath (Join-Path $core.target_directory 'release/slyne.exe') -Destination $exe
    Copy-Item -LiteralPath (Join-Path $desktop.target_directory 'release/slyne-desktop.exe') -Destination $ui
    if ($SigningThumbprint) {
        Add-ReleaseSignature $exe
        Add-ReleaseSignature $ui
        Add-ReleaseSignature $filter
    }
    & $Wix build -arch x64 -d "Version=$version" -d "Payload=$exe" -d "Desktop=$ui" -d "WslFilter=$filter" -d "WslLicense=$license" -d "WslNotice=$notice" -o $msi packaging/slyne.wxs
    if ($LASTEXITCODE) { throw 'MSI build failed' }
    if ($SigningThumbprint) { Add-ReleaseSignature $msi }
    Compress-Archive -Path $exe, $ui, $filter, $license, $notice, slyne.example.toml, README.md -DestinationPath $zip -Force
    # The release CDN remains usable when GitHub throttles anonymous API clients.
    $manifest = Join-Path $PWD 'dist/slyne-update.json'
    $releaseInfo = @{
        tag_name = $tag
        draft = $false
        prerelease = $false
        assets = @(@{
            name = "$name.msi"
            state = 'uploaded'
            size = (Get-Item -LiteralPath $msi).Length
            digest = 'sha256:' + (Get-FileHash -LiteralPath $msi).Hash.ToLowerInvariant()
        })
    } | ConvertTo-Json -Depth 4 -Compress
    [IO.File]::WriteAllText($manifest, $releaseInfo)
    $files = @($msi, $zip, $sources, $manifest)
    Get-FileHash -Algorithm SHA256 -LiteralPath $files | Format-List Path, Hash
    if (!$Publish) { return }

    $head = Invoke-RestMethod @api -Uri "$repo/commits/main"
    if ($head.sha -ne $commit) { throw 'main has advanced. Rebuild before publishing.' }
    $json = @{
        tag_name = $tag
        target_commitish = $commit
        name = "Slyne $tag"
        body = $Notes
        draft = $true
        prerelease = $false
    } | ConvertTo-Json
    $draft = Invoke-RestMethod @api -Method Post -Uri "$repo/releases" -ContentType 'application/json' -Body ([Text.Encoding]::UTF8.GetBytes($json))
    if (!$draft.draft -or $draft.tag_name -ne $tag) { throw 'Unexpected release state' }
    $id = $draft.id
    foreach ($path in $files) {
        $file = Get-Item -LiteralPath $path
        $digest = 'sha256:' + (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
        $upload = "https://uploads.github.com/repos/mengwEX/slyne/releases/$id/assets?name=$($file.Name)"
        $asset = Invoke-RestMethod @api -Uri $upload -Method Post -InFile $path -ContentType 'application/octet-stream'
        if ($asset.state -ne 'uploaded' -or $asset.name -cne $file.Name -or $asset.size -ne $file.Length -or $asset.digest -cne $digest) {
            throw "Asset verification failed. $tag remains a draft."
        }
    }
    $release = Invoke-RestMethod @api -Uri "$repo/releases/$id" -Method Patch -ContentType 'application/json' -Body '{"draft":false,"make_latest":"true"}'
    Write-Output $release.html_url
}
finally {
    if ($releasePayload) {
        foreach ($name in @('slyne.exe', 'Slyne.Desktop.exe', 'Slyne.WslFilter.dll', 'ProxiFyre-LICENSE.txt', 'WSL-FILTER-NOTICE.txt')) {
            $file = Join-Path $releasePayload.FullName $name
            if (Test-Path -LiteralPath $file) { Remove-Item -LiteralPath $file }
        }
        Remove-Item -LiteralPath $releasePayload.FullName
    }
    Pop-Location
}
