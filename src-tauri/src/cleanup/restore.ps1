$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
$bin=(New-Object -ComObject Shell.Application).Namespace(10)
$dst=$env:DI_RESTORE_DEST
$parent=[IO.Path]::GetDirectoryName($dst)
$name=[IO.Path]::GetFileName($dst)
$matchesInBin=@(foreach($item in $bin.Items()){
    if($item.ExtendedProperty('System.Recycle.DeletedFrom') -eq $parent -and
       $item.ExtendedProperty('System.FileName') -eq $name -and !$item.IsFolder){$item}
})
if(!$env:DI_RESTORE_SOURCE){
    ConvertTo-Json -InputObject @($matchesInBin | ForEach-Object {$_.Path}) -Compress
    exit 0
}
$selected=@($matchesInBin | Where-Object {$_.Path -eq $env:DI_RESTORE_SOURCE})
if($selected.Count -ne 1 -or (Test-Path -LiteralPath $dst) -or !(Test-Path -LiteralPath $parent -PathType Container)){exit 2}
$selected[0].InvokeVerb('undelete')
for($n=0;$n -lt 100;$n++){
    if(Test-Path -LiteralPath $dst -PathType Leaf){exit 0}
    Start-Sleep -Milliseconds 100
}
exit 3
