#requires -Version 7.0
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# Compile and exercise both C# path component encoders with the shared vectors.
$pluginRoot = [System.IO.Path]::GetFullPath([System.IO.Path]::Combine($PSScriptRoot, '..', '..'))
$exporterPath = [System.IO.Path]::Combine(
    $pluginRoot, 'Source', 'RurealGlue', 'Exporter', 'PathEncoding.cs')
$buildRulesPath = [System.IO.Path]::Combine(
    $pluginRoot, 'Source', 'Rureal', 'Rureal.Build.cs')

$vectors = @(
    @('RurealExampleEditor', 'RurealExampleEditor'),
    @('My Target', 'My%20Target'),
    @('Módulo/名前', 'M%C3%B3dulo%2F%E5%90%8D%E5%89%8D'),
    @('a%b', 'a%25b'),
    @('', '%00'),
    @('A_B-c9', 'A_B-c9'),
    @('x.y', 'x%2Ey'),
    @('😀', '%F0%9F%98%80')
)

$exporterSource = [System.IO.File]::ReadAllText($exporterPath)
Add-Type -TypeDefinition $exporterSource
$exporterMethod = [RurealGlue.Exporter.PathEncoding].GetMethod(
    'EncodePathComponent',
    [System.Reflection.BindingFlags]'Static, Public')

$buildRulesSource = [System.IO.File]::ReadAllText($buildRulesPath)
$start = $buildRulesSource.IndexOf('private static string EncodePathComponent(string Component)')
if ($start -lt 0) { throw 'Rureal.Build.cs EncodePathComponent was not found.' }
$open = $buildRulesSource.IndexOf('{', $start)
$depth = 0
$end = -1
for ($index = $open; $index -lt $buildRulesSource.Length; $index++) {
    if ($buildRulesSource[$index] -eq '{') { $depth++ }
    elseif ($buildRulesSource[$index] -eq '}') {
        $depth--
        if ($depth -eq 0) { $end = $index; break }
    }
}
if ($end -lt 0) { throw 'Rureal.Build.cs EncodePathComponent body is unterminated.' }
$method = $buildRulesSource.Substring($start, $end - $start + 1)
Add-Type -TypeDefinition ("public static class BuildPathEncoding { " + $method + " }")
$buildMethod = [BuildPathEncoding].GetMethod(
    'EncodePathComponent',
    [System.Reflection.BindingFlags]'Static, NonPublic')

$failures = [System.Collections.Generic.List[string]]::new()
foreach ($vector in $vectors) {
    $input = [string]$vector[0]
    $expected = [string]$vector[1]
    $actualExporter = [string]$exporterMethod.Invoke($null, @($input))
    $actualBuild = [string]$buildMethod.Invoke($null, @($input))
    if ($actualExporter -cne $expected) {
        $failures.Add("exporter '$input' -> '$actualExporter' (expected '$expected')")
    }
    if ($actualBuild -cne $expected) {
        $failures.Add("Build.cs '$input' -> '$actualBuild' (expected '$expected')")
    }
}
if ($failures.Count -gt 0) {
    $failures | ForEach-Object { Write-Error $_ }
    exit 1
}
Write-Output "Path encoding vectors passed: $($vectors.Count) (exporter + Build.cs)"
