$ErrorActionPreference = 'Stop'
$target = $env:DISK_INSPECTOR_UPDATE_TARGET
$staging = $env:DISK_INSPECTOR_UPDATE_STAGE
$incoming = [IO.Path]::Combine($staging, 'replacement.exe')
$backup = [IO.Path]::Combine($staging, 'previous.exe')
$rejected = [IO.Path]::Combine($staging, 'failed.exe')
$expected = $env:DISK_INSPECTOR_UPDATE_SHA256
$errorFile = $env:DISK_INSPECTOR_UPDATE_ERROR
$parentExited = $false
$keepBackup = $false
$replaceError = $null
try {
    $parent = Get-Process -Id ([int]$env:DISK_INSPECTOR_UPDATE_PID) -ErrorAction SilentlyContinue
    if ($parent -and -not $parent.WaitForExit(20000)) { throw 'Disk Inspector did not close' }
    $parentExited = $true
    if ((Get-FileHash -LiteralPath $incoming -Algorithm SHA256).Hash -ne $expected) {
        throw 'The downloaded file failed verification'
    }
    for ($attempt = 0; ; $attempt++) {
        try {
            [IO.File]::Replace($incoming, $target, $backup)
            break
        } catch {
            if ($attempt -ge 15 -or [IO.File]::Exists($backup) -or -not [IO.File]::Exists($target)) {
                $replaceError = 'Не удалось заменить файл ' + $target + '. Проверь доступ к папке, закрой другие экземпляры приложения и повтори установку.'
                throw
            }
            Start-Sleep -Milliseconds 250
        }
    }
    $updated = Start-Process -FilePath $target -WorkingDirectory ([IO.Path]::GetDirectoryName($target)) -PassThru
    if ($updated.WaitForExit(4000) -and $updated.ExitCode -ne 0) { throw 'The new version could not start' }
} catch {
    $message = if ($replaceError) { $replaceError } else { 'Не удалось установить обновление. Попробуй ещё раз.' }
    if ([IO.File]::Exists($backup)) {
        try {
            if ([IO.File]::Exists($target)) {
                [IO.File]::Replace($backup, $target, $rejected)
            } else {
                [IO.File]::Move($backup, $target)
            }
        } catch {
            $keepBackup = $true
            $message = 'Не удалось восстановить приложение. Резервная копия: ' + $backup
        }
    }
    try { [IO.File]::WriteAllText($errorFile, $message) } catch { }
    if ($parentExited -and -not $keepBackup -and [IO.File]::Exists($target)) {
        Start-Process -FilePath $target -WorkingDirectory ([IO.Path]::GetDirectoryName($target))
    }
} finally {
    if (-not $keepBackup) {
        try { [IO.Directory]::Delete($staging, $true) } catch { }
    }
}
