# Build the Windows stable channel. Only -Publish can create a GitHub Release.
[CmdletBinding()]
param(
    [switch]$Publish,
    [string]$Wix = (Join-Path $PSScriptRoot '..\.wix\wix.exe'),
    [ValidatePattern('^[A-Fa-f0-9]{40}$')]
    [string]$SigningThumbprint,
    [string]$SignTool = 'signtool.exe',
    [string]$Notes = 'Windows x64. Install the MSI or extract the portable archive. External engines are distributed separately.'
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Add-ReleaseSignature([string]$File) {
    & $SignTool sign /sha1 $SigningThumbprint /fd SHA256 /tr 'http://timestamp.digicert.com' /td SHA256 $File
    if ($LASTEXITCODE) { throw "Authenticode signing failed for $File" }
    & $SignTool verify /pa /tw $File
    if ($LASTEXITCODE) { throw "Authenticode verification failed for $File" }
}

$signingDirectory = $null
Push-Location (Join-Path $PSScriptRoot '..')
try {
    if (-not (Test-Path -LiteralPath $Wix -PathType Leaf)) { throw 'Install WiX with dotnet tool install --tool-path .wix wix --version 5.0.2' }
    $metadata = cargo metadata --locked --no-deps --format-version 1
    if ($LASTEXITCODE) { throw 'Could not read Cargo metadata' }
    $version = ($metadata | ConvertFrom-Json).packages[0].version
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
    dotnet build desktop -c Stable -p:Optimize=true -p:SlyneStable=true "-p:Version=$version" --nologo
    if ($LASTEXITCODE) { throw 'Desktop build failed' }
    $exe = (Resolve-Path target/release/slyne.exe).Path
    $ui = (Resolve-Path desktop/bin/Stable/net48/Slyne.Desktop.exe).Path
    if ($SigningThumbprint) {
        $signingDirectory = New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ("slyne-signing-" + [Guid]::NewGuid()))
        Copy-Item -LiteralPath @($exe, $ui, "$ui.config") -Destination $signingDirectory.FullName
        $exe = Join-Path $signingDirectory.FullName 'slyne.exe'
        $ui = Join-Path $signingDirectory.FullName 'Slyne.Desktop.exe'
        Add-ReleaseSignature $exe
        Add-ReleaseSignature $ui
    }
    New-Item -ItemType Directory -Force dist | Out-Null
    & $Wix build -arch x64 -d "Version=$version" -d "Payload=$exe" -d "Desktop=$ui" -o $msi packaging/slyne.wxs
    if ($LASTEXITCODE) { throw 'MSI build failed' }
    if ($SigningThumbprint) { Add-ReleaseSignature $msi }
    Compress-Archive -Path $exe, $ui, "$ui.config", slyne.example.toml, README.md -DestinationPath $zip -Force
    $files = @($msi, $zip)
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
    if ($signingDirectory) {
        foreach ($name in @('slyne.exe', 'Slyne.Desktop.exe', 'Slyne.Desktop.exe.config')) {
            $file = Join-Path $signingDirectory.FullName $name
            if (Test-Path -LiteralPath $file) { Remove-Item -LiteralPath $file }
        }
        Remove-Item -LiteralPath $signingDirectory.FullName
    }
    Pop-Location
}
