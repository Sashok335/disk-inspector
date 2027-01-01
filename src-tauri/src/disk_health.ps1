$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)

$disks = @(Get-Disk | Sort-Object -Property Number)
try {
    $partitions = @(Get-Partition)
} catch {
    $partitions = @()
}

$result = @(foreach ($disk in $disks) {
    $counters = $null
    $counterErrors = @()
    try {
        $counters = Get-StorageReliabilityCounter -Disk $disk -ErrorAction SilentlyContinue -ErrorVariable counterErrors
    } catch {
        $counterErrors += $_
    }

    $accessDenied = @($counterErrors | Where-Object {
        $_.CategoryInfo.Category -eq 'PermissionDenied' -or
        $_.Exception -is [System.UnauthorizedAccessException]
    }).Count -gt 0

    $letters = @(foreach ($partition in $partitions) {
        if ($partition.DiskNumber -eq $disk.Number -and $partition.DriveLetter -match '^[A-Za-z]$') {
            '{0}:' -f $partition.DriveLetter
        }
    })
    $health = switch ([string]$disk.HealthStatus) {
        { $_ -in '0', 'Healthy' } { 'healthy' }
        { $_ -in '1', 'Warning' } { 'warning' }
        { $_ -in '2', 'Unhealthy' } { 'unhealthy' }
        default { 'unknown' }
    }

    [pscustomobject]@{
        identifier = if ($disk.UniqueId) { [string]$disk.UniqueId } elseif ($disk.SerialNumber) { [string]$disk.SerialNumber } else { $null }
        number = $disk.Number
        model = if ($disk.Model) { $disk.Model.Trim() } else { $disk.FriendlyName }
        bus = [string]$disk.BusType
        bytes = $disk.Size
        volumes = @($letters | Sort-Object -Unique)
        status = $health
        counterAccessDenied = $accessDenied
        temperature = $counters.Temperature
        wear = $counters.Wear
        maxTemperature = $counters.TemperatureMax
        correctedReads = $counters.ReadErrorsCorrected
        correctedWrites = $counters.WriteErrorsCorrected
        maxReadLatency = $counters.ReadLatencyMax
        maxWriteLatency = $counters.WriteLatencyMax
        cycles = $counters.StartStopCycleCount
        powerOnHours = $counters.PowerOnHours
        readErrors = $counters.ReadErrorsUncorrected
        writeErrors = $counters.WriteErrorsUncorrected
    }
})

ConvertTo-Json -InputObject $result -Depth 3 -Compress
