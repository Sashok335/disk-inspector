$ErrorActionPreference = 'Stop'
$target = $env:DISK_INSPECTOR_UPDATE_TARGET
$destination = $env:DISK_INSPECTOR_UPDATE_DESTINATION
$errorFile = $env:DISK_INSPECTOR_UPDATE_ERROR
$parentExited = $false
$renamed = $false
try {
    $parent = Get-Process -Id ([int]$env:DISK_INSPECTOR_UPDATE_PID) -ErrorAction SilentlyContinue
    if ($parent -and -not $parent.WaitForExit(20000)) { throw 'Disk Inspector did not close' }
    $parentExited = $true
    [IO.File]::Move($target, $destination)
    $renamed = $true
    $app = Start-Process -FilePath $destination -WorkingDirectory ([IO.Path]::GetDirectoryName($destination)) -PassThru
    if ($app.WaitForExit(4000) -and $app.ExitCode -ne 0) { throw 'Disk Inspector could not restart' }
} catch {
    $message = 'Не удалось переименовать EXE и открыть приложение. Проверь доступ к папке и свободно ли имя ' + $destination + '.'
    if ($renamed) {
        try {
            [IO.File]::Move($destination, $target)
        } catch {
            $message = 'Не удалось вернуть прежнее имя. Исполняемый файл находится по пути ' + $destination + '.'
        }
    }
    try { [IO.File]::WriteAllText($errorFile, $message) } catch { }
    if ($parentExited -and [IO.File]::Exists($target)) {
        Start-Process -FilePath $target -WorkingDirectory ([IO.Path]::GetDirectoryName($target))
    }
}
