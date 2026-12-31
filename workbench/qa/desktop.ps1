# Windows smoke test. Use a disposable installation.
param(
    [Parameter(Mandatory)][string]$Program,
    [Parameter(Mandatory)][string]$PairDirectory,
    [Parameter(Mandatory)][string]$Destination,
    [switch]$JsonFirst,
    [string]$Python,
    [string]$Templates,
    [string]$CeladonPatch
)
$ErrorActionPreference='Stop'
$Program=(Resolve-Path -LiteralPath $Program).Path
$PairDirectory=(Resolve-Path -LiteralPath $PairDirectory).Path
$Destination=(New-Item -ItemType Directory -Path $Destination -ErrorAction Stop).FullName
$files=@((Get-ChildItem -LiteralPath $PairDirectory -Filter '*.schem' -File),(Get-ChildItem -LiteralPath $PairDirectory -Filter '*.regions.json' -File))
if ($files.Count -ne 2 -or $files[0].Count -ne 1 -or $files[1].Count -ne 1) { throw 'One SVoxel pair per folder expected' }
Add-Type -AssemblyName System.Drawing
Add-Type -Path (Join-Path $PSScriptRoot 'Native.cs')
function Wait-WorkbenchWindow([string]$ClassName) {
    for($i=0;$i -lt 75;$i++){
        $v=[WBCheck]::Find($child.Id,$ClassName)
        if($v -ne 0){return $v}
        if($child.HasExited){throw "Child exited $($child.ExitCode)"}
        Start-Sleep -Milliseconds 100
    }
    throw "Window not found $ClassName"
}
function Save-WorkbenchScreen([string]$Name) {
    $size=[int[]]::new(4)
    if(-not [WBCheck]::GetClientRect($handle,$size)){throw 'Client bounds unavailable'}
    $bmp=[Drawing.Bitmap]::new($size[2],$size[3],[Drawing.Imaging.PixelFormat]::Format24bppRgb)
    $graphics=[Drawing.Graphics]::FromImage($bmp)
    $dc=$graphics.GetHdc()
    try { if(-not [WBCheck]::PrintWindow($handle,$dc,1)){throw 'PrintWindow failed'} }
    finally { $graphics.ReleaseHdc($dc); $graphics.Dispose() }
    $path=Join-Path $Destination "$Name.png"
    $bmp.Save($path,[Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
    if ((Get-Item -LiteralPath $path).Length -lt 14000) { throw 'Empty desktop capture' }
    return (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash
}
function Invoke-WorkbenchClick([int]$X,[int]$Y) {
    $point=[IntPtr]($Y*65536+$X)
    [void][WBCheck]::PostMessageW($handle,513,1,$point)
    [void][WBCheck]::PostMessageW($handle,514,0,$point)
}
function Select-WorkbenchInput([int]$Index) {
    Invoke-WorkbenchClick 92 (145+$Index*78)
    Set-WorkbenchField $files[$Index].FullName
}
function Set-WorkbenchField([string]$file) {
    $dlg=Wait-WorkbenchWindow '#32770'
    # The common dialog can exist before its editable child is visible during a cold start.
    for ($i=0; $i -lt 90; $i++) {
        Start-Sleep -Milliseconds 100
        $edit=[WBCheck]::FileField($dlg)
        if ($edit -ne 0) {break}
        if ($child.HasExited) {throw 'Workbench exited while opening dialog'}
    }
    if ($edit -eq 0) { throw 'No file field found after waiting for dialog initialization' }
    Start-Sleep -Milliseconds 150
    if ([WBCheck]::SendMessageW($edit,12,0,$file) -eq 0) {throw 'Cannot enter test path'}
    Write-Output "Picking $file"
    Start-Sleep -Milliseconds 150
    [void][WBCheck]::PostMessageW($dlg,273,1,0)
    for($i=0; $i -lt 60; $i++) {
        Start-Sleep -Milliseconds 100
        if([WBCheck]::Find($child.Id,'#32770') -eq 0){return}
    }
    throw 'File dialog did not accept the selected test file'
}
$handle=[IntPtr]::Zero
$child=Start-Process -FilePath $Program -WorkingDirectory (Split-Path -Parent $Program) -WindowStyle Hidden -PassThru
try {
    $handle=Wait-WorkbenchWindow 'SVoxelWorkbenchM3'
    # Give only the off-screen child a drawable surface. PrintWindow returns black for SW_HIDE.
    [void][WBCheck]::SetWindowPos($handle,0,-16000,-16000,1336,882,84)
    Start-Sleep -Milliseconds 350
    $first=Save-WorkbenchScreen 'empty'
    $slot=[int]$JsonFirst.IsPresent
    Select-WorkbenchInput $slot
    Select-WorkbenchInput (1-$slot)
    Start-Sleep -Milliseconds 500
    $ready=Save-WorkbenchScreen 'matched'
    Invoke-WorkbenchClick 136 355
    Start-Sleep -Milliseconds 350
    $open=Save-WorkbenchScreen 'loaded'
    if($first -eq $open -or $ready -eq $open){throw 'Scene did not switch'}
    function Test-ParallelProduction([string]$Expected) {
        $cli=Join-Path (Split-Path -Parent $Program) 'SVoxel.exe'
        if(-not (Test-Path -LiteralPath $cli)){throw 'SVoxel.exe required for concurrency test'}
        if(Test-Path -LiteralPath (Join-Path (Split-Path -Parent $Program) 'workspace')){throw 'Installation already in use'}
        & $Python -B -X utf8 (Join-Path $PSScriptRoot 'replay.py') $cli $Templates (Split-Path -Parent $Program) --paired --installed
        if($LASTEXITCODE -ne 0){throw 'Concurrent production failed'}
        if((Save-WorkbenchScreen 'concurrent') -ne $Expected){throw 'Other project affected scene'}
    }
    if($CeladonPatch) {
        $patch=(Resolve-Path -LiteralPath $CeladonPatch).Path
        $rc=[int[]]::new(4)
        [void][WBCheck]::GetClientRect($handle,$rc)
        function Invoke-EditClick([int]$x,[int]$y) {
            Invoke-WorkbenchClick $x $y
            Start-Sleep -Milliseconds 155
        }
        function Save-EditCopy([string]$folder) {
            $target=Join-Path $Destination $folder
            Invoke-EditClick ($rc[2]-78) 33
            Set-WorkbenchField $target
            for ($i=0;$i -lt 80;$i++) {
                if((Test-Path -LiteralPath "$target/building.regions.json") -and (Test-Path -LiteralPath "$target/building.schem")){return}
                Start-Sleep -Milliseconds 100
            }
            throw 'Export missing'
        }
        Invoke-EditClick 500 29
        Invoke-EditClick 76 215
        Set-WorkbenchField '13 2 13'
        Invoke-EditClick 84 389
        Set-WorkbenchField 'minecraft:oak_log[axis=x]'
        [void](Save-WorkbenchScreen 'single')
        Invoke-EditClick 218 555
        # Exercise a uniform fill and undo it before applying the heterogeneous fixture.
        Invoke-EditClick 76 215
        Set-WorkbenchField '13 2 13  13 2 12'
        Invoke-EditClick 84 389
        Set-WorkbenchField 'minecraft:gold_block'
        [void](Save-WorkbenchScreen 'fill')
        Invoke-EditClick 80 554
        Invoke-EditClick ($rc[2]-263) 32
        Invoke-EditClick 76 215
        Set-WorkbenchField '13 2 9  17 13 13'
        Invoke-EditClick 222 259
        # Display Y=7 on the celadon test model.
        for($n=0;$n -lt 19;$n++){[void][WBCheck]::PostMessageW($handle,256,37,0)}
        Start-Sleep -Milliseconds 350
        [void](Save-WorkbenchScreen 'section')
        Invoke-EditClick ($rc[2]-136) ($rc[3]-74)
        # Look down into the shaft; retain this view through undo, redo and export.
        [void][WBCheck]::PostMessageW($handle,513,1,(300*65536+800))
        [void][WBCheck]::PostMessageW($handle,512,1,(440*65536+800))
        [void][WBCheck]::PostMessageW($handle,514,0,(440*65536+800))
        if(-not [WBCheck]::Zoom($handle,11)){throw 'Zoom failed'}
        Start-Sleep -Milliseconds 300
        [void](Save-WorkbenchScreen 'before')
        Invoke-EditClick 130 433
        Set-WorkbenchField $patch
        $preview=Save-WorkbenchScreen 'preview'
        if($Templates){Test-ParallelProduction $preview}
        Invoke-EditClick 80 554
        Save-EditCopy 'candidate'
        [void](Save-WorkbenchScreen 'committed')
        Invoke-EditClick ($rc[2]-263) 32
        Save-EditCopy 'undo'
        [void](Save-WorkbenchScreen 'restored')
        Invoke-EditClick ($rc[2]-184) 32
        Save-EditCopy 'redo'
        [void](Save-WorkbenchScreen 'redone')
        Write-Output 'PASS GUI single, discard, fill, undo, 3D selection, restrict, patch, commit, undo, redo, three saved pairs'
    } elseif($Templates) {
        Test-ParallelProduction $open
    }
    Write-Output "PASS native window and both file pickers. JSON first = $JsonFirst. Concurrent batch = $([bool]$Templates)."
} finally {
    if($handle -ne 0) {
        $dlg=[WBCheck]::Find($child.Id,'#32770')
        if($dlg -ne 0){[void][WBCheck]::PostMessageW($dlg,16,0,0)}
        [void][WBCheck]::PostMessageW($handle,16,0,0)
    }
    if(-not $child.WaitForExit(4500)){ $child.Kill() }
    $child.Dispose()
}
