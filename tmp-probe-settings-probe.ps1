$ErrorActionPreference = "Stop"
$php = "http://127.0.0.1:8000/api/v1"
$out = Join-Path $PSScriptRoot "tmp-f1c-php.txt"
Set-Content -Path $out -Value "" -Encoding utf8
$respFile = Join-Path $PSScriptRoot "tmp-f1c-resp.txt"
$bodyFile = Join-Path $PSScriptRoot "tmp-f1c-body.json"

$token = (Get-Content (Join-Path $PSScriptRoot "tmp-tok-admin.txt") -Raw).Trim()
$token = $token.Trim()
"TOKEN len=$($token.Length)" | Add-Content $out

function Raw([string]$label, [string]$method, [string]$path, [string]$body = "", [string]$locale = "en", [string]$auth = "bearer") {
    $curlArgs = @('-s', '-o', $respFile, '-w', '%{http_code}', '-X', $method, "$php$path", '-H', 'Accept: application/json', '-H', 'X-SPA-Origin: 1', '-H', "X-SPA-Locale: $locale")
    if ($auth -eq "bearer") { $curlArgs += @('-H', "Authorization: Bearer $token") }
    if ($body -ne "") {
        Set-Content -Path $bodyFile -Value $body -Encoding ascii -NoNewline
        $curlArgs += @('-H', 'Content-Type: application/json', '--data-binary', "@$bodyFile")
    }
    $status = & curl.exe @curlArgs
    $raw = Get-Content $respFile -Raw
    "== $label [$method $path] [$locale] -> $status" | Add-Content $out
    $raw | Add-Content $out
}

Raw "groups" GET "/admin/settings/groups"
Raw "groups id" GET "/admin/settings/groups" "" "id"
Raw "show platform" GET "/admin/settings/platform"
Raw "show identity" GET "/admin/settings/identity"
Raw "show unknown" GET "/admin/settings/nope"
Raw "show unknown id" GET "/admin/settings/nope" "" "id"
Raw "groups guest" GET "/admin/settings/groups" "" "en" "guest"
Raw "update empty" PUT "/admin/settings/platform" '{}'
Raw "update empty id" PUT "/admin/settings/platform" '{}' "id"
Raw "update unknown key" PUT "/admin/settings/platform" '{"platform_jwt_typo":1}'
Raw "update unknown key id" PUT "/admin/settings/platform" '{"platform_jwt_typo":1}' "id"
Raw "update null body" PUT "/admin/settings/platform" 'null'
Raw "update empty array" PUT "/admin/settings/platform" '[]'
Raw "update unknown group" PUT "/admin/settings/nope" '{"platform_jwt_ttl":1}'
Raw "update bool bad" PUT "/admin/settings/platform" '{"platform_hcaptcha_enabled":"yes"}'
Raw "update bool bad2" PUT "/admin/settings/platform" '{"platform_hcaptcha_enabled":2}'
Raw "update int bad" PUT "/admin/settings/platform" '{"platform_jwt_ttl":"abc"}'
Raw "update int decimal" PUT "/admin/settings/platform" '{"platform_jwt_ttl":1.5}'
Raw "update numeric bad" PUT "/admin/settings/platform" '{"platform_inference_default_input_per_million_usd":"abc"}'
Raw "update string too long" PUT "/admin/settings/platform" ('{"platform_mail_from_name":"' + ('a' * 256) + '"}')
Raw "update string number" PUT "/admin/settings/platform" '{"platform_mail_from_name":5}'
Raw "update enum bad" PUT "/admin/settings/platform" '{"platform_notifications_delivery":"carrier-pigeon"}'
Raw "update multi bad" PUT "/admin/settings/platform" '{"platform_jwt_ttl":"abc","platform_hcaptcha_enabled":2,"platform_mail_from_name":5}'
Raw "update multi bad id" PUT "/admin/settings/platform" '{"platform_jwt_ttl":"abc","platform_hcaptcha_enabled":2,"platform_mail_from_name":5}' "id"
Raw "update ok" PUT "/admin/settings/platform" '{"platform_jwt_ttl":251}'
Raw "restore" PUT "/admin/settings/platform" '{"platform_jwt_ttl":250}'
Raw "update identity ok" PUT "/admin/settings/identity" '{"identity_discord_connections_snapshot_max_age_minutes":61}'
Raw "restore identity" PUT "/admin/settings/identity" '{"identity_discord_connections_snapshot_max_age_minutes":60}'

Get-Content $out | Write-Host -NoNewline

