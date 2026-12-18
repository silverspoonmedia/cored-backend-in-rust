$token = (Get-Content "C:\laragon\www\cored-backend\tmp-token.txt" -Raw).Trim()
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
    $raw = (Get-Content "$PSScriptRoot\tmp-resp.txt" -Raw)
    if ($raw.Length -gt 200) { $raw = $raw.Substring(0, 200) + "..." }
    "$label [$locale] $out $raw"
}

Probe "groups id" GET "/admin/settings/groups" "" "id"
Probe "unknown group id" GET "/admin/settings/nope" "" "id"
Probe "show identity id" GET "/admin/settings/identity" "" "id"
Probe "unknown group + invalid payload" PUT "/admin/settings/nope" '{"platform_jwt_ttl":"abc"}'
Probe "unknown group + valid payload" PUT "/admin/settings/nope" '{"platform_jwt_ttl":300}'
Probe "update id" PUT "/admin/settings/platform" '{"platform_jwt_ttl":250}' "id"
Probe "groups no token" GET "/admin/settings/groups" ""
Probe "groups bad token" GET "/admin/settings/groups" "" "en"
Probe "put without body" PUT "/admin/settings/platform" ""
Probe "put array field" PUT "/admin/settings/platform" '{"platform_jwt_ttl":[1,2]}'
