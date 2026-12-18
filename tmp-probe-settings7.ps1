$token = (Get-Content "C:\laragon\www\cored-backend\tmp-tok-admin.txt" -Raw).Trim()
$base = "http://127.0.0.1:8000/api/v1"

function Raw([string]$label, [string]$json, [string]$locale = "en", [string]$ctype = "application/json") {
    $file = Join-Path $PSScriptRoot "tmp-body.json"
    Set-Content -Path $file -Value $json -Encoding ascii -NoNewline
    $out = & curl.exe -s -o "$PSScriptRoot\tmp-resp.txt" -w "%{http_code}" -X PUT "$base/admin/settings/platform" `
        -H "Accept: application/json" -H "X-SPA-Origin: 1" -H "X-SPA-Locale: $locale" `
        -H "Authorization: Bearer $token" -H "Content-Type: $ctype" --data-binary "@$file"
    $raw = (Get-Content "$PSScriptRoot\tmp-resp.txt" -Raw)
    if ($raw.Length -gt 260) { $raw = $raw.Substring(0, 260) + "..." }
    "$label [$locale] $out $raw"
}

Raw "empty object" '{}'
Raw "empty array" '[]'
Raw "null" 'null'
Raw "string body" '"x"'
Raw "empty payload id" '{}' "id"
Raw "unknown key typo spelling" '{"platform.jwt.typo":1}'
Raw "unknown key typo spelling id" '{"platform.jwt.typo":1}' "id"
Raw "unknown key both" '{"platform_jwt_typo":1}'
Raw "unknown key both id" '{"platform_jwt_typo":1}' "id"
Raw "unknown key + dot-known" '{"platform_jwt_typo":1,"platform.jwt.ttl":250}'
