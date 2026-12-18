$token = (Get-Content "C:\laragon\www\cored-backend\tmp-token.txt" -Raw).Trim()
$base = "http://127.0.0.1:8000/api/v1"

function Probe([string]$label, [string]$method, [string]$path, [string]$json, [string]$locale = "en") {
    $file = Join-Path $PSScriptRoot "tmp-body.json"
    Set-Content -Path $file -Value $json -Encoding ascii -NoNewline
    $out = & curl.exe -s -o "$PSScriptRoot\tmp-resp.txt" -w "%{http_code}" -X $method "$base$path" `
        -H "Accept: application/json" -H "X-SPA-Origin: 1" -H "X-SPA-Locale: $locale" `
        -H "Authorization: Bearer $token" -H "Content-Type: application/json" --data-binary "@$file"
    $content = Get-Content "$PSScriptRoot\tmp-resp.txt" -Raw
    "$label [$method $path] [$locale] $out $content"
}

Probe "unknown key" PUT "/admin/settings/platform" '{"platform_jwt_typo":1}'
Probe "bool bad" PUT "/admin/settings/platform" '{"platform_hcaptcha_enabled":"nope"}'
Probe "bool ok" PUT "/admin/settings/platform" '{"platform_hcaptcha_enabled":"1"}'
Probe "bool revert" PUT "/admin/settings/platform" '{"platform_hcaptcha_enabled":true}'
Probe "bool number" PUT "/admin/settings/platform" '{"platform_hcaptcha_enabled":1}'
Probe "int string" PUT "/admin/settings/platform" '{"platform_jwt_ttl":"300"}'
Probe "int fraction" PUT "/admin/settings/platform" '{"platform_jwt_ttl":1.5}'
Probe "int null" PUT "/admin/settings/platform" '{"platform_jwt_ttl":null}'
Probe "int revert" PUT "/admin/settings/platform" '{"platform_jwt_ttl":250}'
Probe "float string" PUT "/admin/settings/platform" '{"platform_inference_default_input_per_million_usd":"3.25"}'
Probe "float revert" PUT "/admin/settings/platform" '{"platform_inference_default_input_per_million_usd":2.5}'
Probe "string numeric" PUT "/admin/settings/platform" '{"platform_mail_from_name":123}'
Probe "string bool" PUT "/admin/settings/platform" '{"platform_mail_from_name":true}'
Probe "string array" PUT "/admin/settings/platform" '{"platform_mail_from_name":["a"]}'
Probe "enum ok" PUT "/admin/settings/platform" '{"platform_notifications_delivery":"polling"}'
Probe "enum revert" PUT "/admin/settings/platform" '{"platform_notifications_delivery":"realtime"}'
Probe "discord string" PUT "/admin/settings/identity" '{"identity_discord_connections_snapshot_max_age_minutes":"61"}'
Probe "discord revert" PUT "/admin/settings/identity" '{"identity_discord_connections_snapshot_max_age_minutes":60}'
Probe "dot spelling" PUT "/admin/settings/platform" '{"platform.jwt.ttl":240}'
Probe "dot spelling revert" PUT "/admin/settings/platform" '{"platform.jwt.ttl":250}'
