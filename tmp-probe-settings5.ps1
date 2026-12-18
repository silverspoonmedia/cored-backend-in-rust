$token = (Get-Content "C:\laragon\www\cored-backend\tmp-token-finance.txt" -Raw).Trim()
$base = "http://127.0.0.1:8000/api/v1"

function Probe([string]$label, [string]$json, [string]$locale = "") {
    $file = Join-Path $PSScriptRoot "tmp-body.json"
    Set-Content -Path $file -Value $json -Encoding ascii -NoNewline
    $hdr = @("-H", "Accept: application/json", "-H", "X-SPA-Origin: 1", "-H", "Authorization: Bearer $token")
    if ($locale) { $hdr += @("-H", "X-SPA-Locale: $locale") }
    $out = & curl.exe -s -o "$PSScriptRoot\tmp-resp.txt" -w "%{http_code}" -X PUT "$base/admin/settings/platform" @hdr -H "Content-Type: application/json" --data-binary "@$file"
    $parsed = Get-Content "$PSScriptRoot\tmp-resp.txt" -Raw | ConvertFrom-Json
    "$label [$locale] $out $($parsed.message) $($parsed.errors | ConvertTo-Json -Compress)"
}

Probe "finance no header" '{"platform_jwt_ttl":"abc"}'
Probe "finance id header" '{"platform_jwt_ttl":"abc"}' "id"
Probe "finance unknown key" '{"platform_jwt_typo":1}'
