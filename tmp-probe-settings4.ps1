$token = (Get-Content "C:\laragon\www\cored-backend\tmp-token.txt" -Raw).Trim()
$base = "http://127.0.0.1:8000/api/v1"

function Probe([string]$label, [string]$json, [string]$locale = "en") {
    $file = Join-Path $PSScriptRoot "tmp-body.json"
    Set-Content -Path $file -Value $json -Encoding ascii -NoNewline
    $out = & curl.exe -s -o "$PSScriptRoot\tmp-resp.txt" -w "%{http_code}" -X PUT "$base/admin/settings/platform" `
        -H "Accept: application/json" -H "X-SPA-Origin: 1" -H "X-SPA-Locale: $locale" `
        -H "Authorization: Bearer $token" -H "Content-Type: application/json" --data-binary "@$file"
    $parsed = Get-Content "$PSScriptRoot\tmp-resp.txt" -Raw | ConvertFrom-Json
    if ($parsed.message) { "$label [$locale] $out msg=$($parsed.message) err=$($parsed.errors | ConvertTo-Json -Compress)" }
    else { "$label [$locale] $out success" }
}

$long = "a" * 300
Probe "long string" "{`"platform_mail_from_name`":`"$long`"}"
Probe "long string id" "{`"platform_mail_from_name`":`"$long`"}" "id"
Probe "array for int" '{"platform_jwt_ttl":[1,2]}'
Probe "object for string" '{"platform_mail_from_name":{"a":1}}'
Probe "two bad fields" '{"platform_jwt_ttl":"abc","platform_mail_from_name":123}'
Probe "enum number" '{"platform_notifications_delivery":1}'
Probe "empty string for string" '{"platform_mail_from_name":""}'
Probe "empty string for int" '{"platform_jwt_ttl":""}'
