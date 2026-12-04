# Signs files in place through SignPath (Windows runners). The files are sent
# as one zip keeping their paths under -Root, which is the layout the artifact
# configuration (.signpath/artifact-configurations/<slug>.xml) describes, and
# the signed copies are unpacked over the originals.
#
# Environment: SIGNPATH_API_TOKEN, SIGNPATH_ORGANIZATION_ID,
# SIGNPATH_PROJECT_SLUG, SIGNPATH_POLICY (signing policy slug).
param(
	[Parameter(Mandatory)][string]$Configuration,
	[Parameter(Mandatory)][string]$Root,
	[Parameter(Mandatory)][string[]]$Paths
)
$ErrorActionPreference = 'Stop'

if (-not (Get-Module -ListAvailable -Name SignPath)) {
	Install-Module -Name SignPath -Scope CurrentUser -Force
}

$work = Join-Path $env:RUNNER_TEMP "signpath-$Configuration"
New-Item -ItemType Directory -Force -Path $work | Out-Null
$unsigned = Join-Path $work 'unsigned.zip'
$signed = Join-Path $work 'signed.zip'
Remove-Item -Force -ErrorAction SilentlyContinue $unsigned, $signed

Push-Location $Root
try {
	$files = @($Paths | ForEach-Object { Get-ChildItem -Path $_ -File } |
		ForEach-Object { (Resolve-Path -Relative $_.FullName).Substring(2).Replace('\', '/') })
	if ($files.Count -eq 0) { throw "nothing to sign in $Root for: $Paths" }
	Write-Host "Signing ($Configuration):`n  $($files -join "`n  ")"

	# Windows' own tar (bsdtar) writes zips with forward slashes; Git's does not write zips.
	& "$env:SystemRoot\System32\tar.exe" -a -c -f $unsigned @files
	if ($LASTEXITCODE -ne 0) { throw "tar failed ($LASTEXITCODE)" }

	Submit-SigningRequest `
		-InputArtifactPath $unsigned `
		-ApiToken $env:SIGNPATH_API_TOKEN `
		-OrganizationId $env:SIGNPATH_ORGANIZATION_ID `
		-ProjectSlug $env:SIGNPATH_PROJECT_SLUG `
		-SigningPolicySlug $env:SIGNPATH_POLICY `
		-ArtifactConfigurationSlug $Configuration `
		-WaitForCompletion `
		-OutputArtifactPath $signed `
		-Force

	Expand-Archive -Path $signed -DestinationPath . -Force
}
finally {
	Pop-Location
}
