[CmdletBinding(DefaultParameterSetName = 'Next')]
param(
    [Parameter(ParameterSetName = 'Prepare', Mandatory)]
    [switch]$Prepare,
    [Parameter(ParameterSetName = 'Validate', Mandatory)]
    [ValidatePattern('^v[1-9][0-9]{3}\.([1-9]|1[0-2])\.(0|[1-9][0-9]*)$')]
    [string]$Tag
)

$ErrorActionPreference = 'Stop'
$manifest = Get-Content Cargo.toml -Raw
$lock = Get-Content Cargo.lock -Raw
$current = (cargo metadata --no-deps --format-version 1 | ConvertFrom-Json).packages |
    Where-Object name -eq 'fingerprint' | Select-Object -ExpandProperty version
if ($LASTEXITCODE -ne 0 -or !$current) { throw 'Cannot read the fingerprint package version.' }

$lockPattern = '(?m)(^name = "fingerprint"\r?\nversion = ")' + [regex]::Escape($current) + '"'
if ($lock -cnotmatch $lockPattern) { throw 'Cargo.lock does not match Cargo.toml.' }

if ($Tag) {
    if ($Tag -cne "v$current") { throw "Tag must match v$current." }
    return $current
}

$month = [datetime]::UtcNow.ToString('yyyy.M', [cultureinfo]::InvariantCulture)
$prefix = "v$month."
$tags = git tag --list "$prefix*"
if ($LASTEXITCODE -ne 0) { throw 'Cannot list release tags.' }
$next = 0
foreach ($name in $tags) {
    $suffix = $name.Substring($prefix.Length)
    if ($suffix -match '^(0|[1-9][0-9]*)$') {
        $next = [Math]::Max([long]$next, [long]$suffix + 1)
    }
}
$version = "$month.$next"
if ($Prepare -and $current -ne $version) {
    $line = '(?m)^version = "' + [regex]::Escape($current) + '"'
    if ([regex]::Matches($manifest, $line).Count -ne 1) { throw 'Expected one package version.' }
    $manifest -creplace $line, "version = `"$version`"" | Set-Content Cargo.toml -NoNewline -Encoding utf8NoBOM
    $lock -creplace $lockPattern, ('${1}' + $version + '"') | Set-Content Cargo.lock -NoNewline -Encoding utf8NoBOM
}
return $version
