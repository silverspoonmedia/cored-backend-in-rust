$ErrorActionPreference = "Stop"
$php = "http://127.0.0.1:8000/api/v1"
$out = Join-Path $PSScriptRoot "tmp-f1c-edge.txt"
Set-Content -Path $out -Value "" -Encoding utf8
$respFile = Join-Path $PSScriptRoot "tmp-f1c-resp2.txt"
$bodyFile = Join-Path $PSScriptRoot "tmp-f1c-body2.json"
$token = (Get-Content (Join-Path $PSScriptRoot "tmp-tok-admin.txt") -Raw).Trim()

function Raw([string]$label, [string]$body) {
    Set-Content -Path $bodyFile -Value $body -Encoding ascii -NoNewline
    $status = & curl.exe -s -o $respFile -w '%{http_code}' -X PUT "$php/admin/settings/platform" -H 'Accept: application/json' -H 'X-SPA-Origin: 1' -H 'X-SPA-Locale: en' -H "Authorization: Bearer $token" -H 'Content-Type: application/json' --data-binary "@$bodyFile"
    $raw = (Get-Content $respFile -Raw).Trim()
    "== $label -> $status $raw" | Add-Content $out
}
function RawGroup([string]$label, [string]$group, [string]$body) {
    Set-Content -Path $bodyFile -Value $body -Encoding ascii -NoNewline
    $status = & curl.exe -s -o $respFile -w '%{http_code}' -X PUT "$php/admin/settings/$group" -H 'Accept: application/json' -H 'X-SPA-Origin: 1' -H 'X-SPA-Locale: en' -H "Authorization: Bearer $token" -H 'Content-Type: application/json' --data-binary "@$bodyFile"
    $raw = (Get-Content $respFile -Raw).Trim()
    "== $label -> $status $raw" | Add-Content $out
}

Raw "int null" '{"platform_jwt_ttl":null}'
Raw "numeric null" '{"platform_inference_default_input_per_million_usd":null}'
Raw "string null" '{"platform_mail_from_name":null}'
Raw "bool null" '{"platform_hcaptcha_enabled":null}'
Raw "enum null" '{"platform_notifications_delivery":null}'
Raw "enum num5" '{"platform_notifications_delivery":5}'
Raw "string empty" '{"platform_mail_from_name":""}'
Raw "int spaces" '{"platform_jwt_ttl":" 1 "}'
Raw "int leading zero" '{"platform_jwt_ttl":"0300"}'
Raw "int huge" '{"platform_jwt_ttl":"9999999999999999999999"}'
Raw "numeric spaces" '{"platform_inference_default_input_per_million_usd":" 5 "}'
Raw "numeric exp" '{"platform_inference_default_input_per_million_usd":"1e3"}'
Raw "numeric bool" '{"platform_inference_default_input_per_million_usd":true}'
Raw "bool string1" '{"platform_hcaptcha_enabled":"1"}'
Raw "bool false" '{"platform_hcaptcha_enabled":false}'
Raw "dot spelling" '{"platform.jwt.ttl":252}'
Raw "restore ttl" '{"platform_jwt_ttl":250}'
Raw "mail restore" '{"platform_mail_from_name":"Laravel"}'
RawGroup "identity zero" "identity" '{"identity_discord_connections_snapshot_max_age_minutes":0}'
RawGroup "identity restore" "identity" '{"identity_discord_connections_snapshot_max_age_minutes":60}'

Get-Content $out | Write-Host -NoNewline
