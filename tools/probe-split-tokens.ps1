$path = 'C:\laragon\www\cored-backend\storage\tokens.txt'
$raw = [System.IO.File]::ReadAllText($path)
$lines = [System.Text.RegularExpressions.Regex]::Split($raw, "`r`n|`n")
foreach ($line in $lines) {
    if ($line.Length -eq 0) { continue }
    $idx = $line.IndexOf('=>')
    $email = $line.Substring(0, $idx).Trim()
    $token = $line.Substring($idx + 2).Trim()
    $file = "C:\laragon\www\cored-backend\storage\token-$($email.Split('@')[0]).txt"
    [System.IO.File]::WriteAllText($file, $token)
    "$email len=$($token.Length)"
}
