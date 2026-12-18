$token = (Get-Content "C:\laragon\www\cored-backend\tmp-tok-admin.txt" -Raw).Trim()
$base = "http://127.0.0.1:8000/api/v1"

function Probe([string]$label, [string]$method, [string]$path, [string]$json, [string]$locale = "en") {
    $file = Join-Path $PSScriptRoot "tmp-body.json"
    Set-Content -Path $file -Value $json -Encoding ascii -NoNewline
    if ($json) {
        $out = & curl.exe -s -o "$PSScriptRoot\tmp-resp.txt" -w "%{http_code}" -X $method "$base$path" `
            -H "Accept: application/json" -H "X-SPA-Origin: 1" -H "X-SPA-Locale: $locale" `
            -H "Authorization: Bearer $token" -H "Content-Type: application/json" --data-binary "@$file"
    } else {
        $out = & curl.exe -s -o "$PSScriptRoot\tmp-resp.txt" -w "%{http_code}" -X $method "$base$path" `
            -H "Accept: application/json" -H "X-SPA-Origin: 1" -H "X-SPA-Locale: $locale" `
            -H "Authorization: Bearer $token"
    }
    $raw = Get-Content "$PSScriptRoot\tmp-resp.txt" -Raw
    if ($raw.Length -gt 400) { $raw = $raw.Substring(0, 400) + "..." }
    "$label [$locale] $out $raw"
}

Probe "groups" GET "/admin/settings/groups" ""
Probe "groups id" GET "/admin/settings/groups" "" "id"
Probe "show identity" GET "/admin/settings/identity" ""
Probe "unknown group" GET "/admin/settings/nope" ""
Probe "unknown group id" GET "/admin/settings/nope" "" "id"
Probe "empty payload" PUT "/admin/settings/platform" '{}'
Probe "empty payload id" PUT "/admin/settings/platform" '{}' "id"
Probe "unknown key" PUT "/admin/settings/platform" '{"platform.jwt_typo":1}'
Probe "unknown key id" PUT "/admin/settings/platform" '{"platform.jwt_typo":1}' "id"
Probe "bool bad" PUT "/admin/settings/platform" '{"platform_hcaptcha_enabled":"nope"}'
Probe "bool bad id" PUT "/admin/settings/platform" '{"platform_hcaptcha_enabled":"nope"}' "id"
Probe "int bad" PUT "/admin/settings/platform" '{"platform_jwt_ttl":"abc"}'
Probe "int bad id" PUT "/admin/settings/platform" '{"platform_jwt_ttl":"abc"}' "id"
Probe "numeric bad" PUT "/admin/settings/platform" '{"platform_inference_default_input_per_million_usd":"abc"}'
Probe "numeric bad id" PUT "/admin/settings/platform" '{"platform_inference_default_input_per_million_usd":"abc"}' "id"
Probe "string bad" PUT "/admin/settings/platform" '{"platform_mail_from_name":["a"]}'
Probe "string bad id" PUT "/admin/settings/platform" '{"platform_mail_from_name":["a"]}' "id"
Probe "enum bad" PUT "/admin/settings/platform" '{"platform_notifications_delivery":"nope"}'
Probe "enum bad id" PUT "/admin/settings/platform" '{"platform_notifications_delivery":"nope"}' "id"
Probe "two bad" PUT "/admin/settings/platform" '{"platform_jwt_ttl":"abc","platform_mail_from_name":[1]}'
Probe "two bad id" PUT "/admin/settings/platform" '{"platform_jwt_ttl":"abc","platform_mail_from_name":[1]}' "id"
Probe "unknown + bad" PUT "/admin/settings/platform" '{"platform_jwt_ttl":"abc","platform_jwt_typo":1}'
Probe "dot key ok" PUT "/admin/settings/platform" '{"platform.jwt.ttl":250}'
Probe "dot key revert" PUT "/admin/settings/platform" '{"platform_jwt_ttl":250}'
Probe "int string ok" PUT "/admin/settings/platform" '{"platform_jwt_ttl":"300"}'
Probe "int string revert" PUT "/admin/settings/platform" '{"platform_jwt_ttl":250}'
Probe "int float ok" PUT "/admin/settings/platform" '{"platform_jwt_ttl":251.9}'
Probe "int revert" PUT "/admin/settings/platform" '{"platform_jwt_ttl":250}'
Probe "numeric bool" PUT "/admin/settings/platform" '{"platform_inference_default_input_per_million_usd":true}'
Probe "string numeric ok" PUT "/admin/settings/platform" '{"platform_mail_from_name":123}'
Probe "string numeric revert" PUT "/admin/settings/platform" '{"platform_mail_from_name":"Laravel"}'
